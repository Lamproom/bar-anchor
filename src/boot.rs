//! A drawer process's startup, the same in every app: `--version`, the GTK
//! application, joining the one-drawer-at-a-time group, the message loop,
//! config watches, and leaving cleanly on SIGTERM.
//!
//! ```ignore
//! fn main() -> glib::ExitCode {
//!     if boot::version_flag("tannoy-board", env!("CARGO_PKG_VERSION")) {
//!         return glib::ExitCode::SUCCESS;
//!     }
//!     let app = boot::application("io.github.nathanielinman.Tannoy");
//!     boot::on_activate_once(&app, |app| {
//!         let (tx, rx) = async_channel::unbounded();
//!         let drawers = boot::join_drawers("tannoy", &tx, || Msg::OtherDrawerOpened);
//!         let d = Drawer::new(app, &panel, Options::new("tannoy", "Tannoy"));
//!         boot::on_terminate({ let (d, app) = (d.clone(), app.clone()); move || d.quit(&app) });
//!         boot::run_loop(rx, drawers, move |msg| board.handle(msg));
//!     });
//!     app.run_with_args::<&str>(&[])
//! }
//! ```

use crate::drawers;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// Prints `<bin> <version>` and returns true when the arguments ask for it
/// (`--version`, `-V`).
pub fn version_flag(bin: &str, version: &str) -> bool {
    let asked = std::env::args()
        .skip(1)
        .any(|a| a == "--version" || a == "-V");
    if asked {
        println!("{bin} {version}");
    }
    asked
}

/// The drawer's GTK application. Non-unique: the app's daemon decides when a
/// drawer starts, and a second one (a development run, a nested session)
/// must not hand itself to the first over D-Bus.
pub fn application(app_id: &str) -> gtk::Application {
    gtk::Application::builder()
        .application_id(app_id)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build()
}

/// Runs `f` on the first activation only, and keeps the application alive
/// with no window shown (a closed drawer has none).
pub fn on_activate_once(app: &gtk::Application, f: impl FnOnce(&gtk::Application) + 'static) {
    let f = RefCell::new(Some(f));
    app.connect_activate(move |app| {
        if let Some(f) = f.borrow_mut().take() {
            std::mem::forget(app.hold());
            f(app);
        }
    });
}

/// Joins the one-drawer-at-a-time group: when another app's drawer opens,
/// `msg()` arrives on `tx`. Keep the listener alive as long as the drawer
/// (hand it to [`run_loop`]). A failure is reported and the drawer goes on
/// alone.
pub fn join_drawers<M: Send + 'static>(
    name: &str,
    tx: &async_channel::Sender<M>,
    msg: fn() -> M,
) -> Option<drawers::Listener> {
    let tx = tx.clone();
    drawers::listen(name, move || {
        let _ = tx.send_blocking(msg());
    })
    .inspect_err(|e| eprintln!("{name}: one drawer at a time is off: {e}"))
    .ok()
}

/// Like [`join_drawers`], except it checks `open` on the listener thread and
/// drops notifications while the drawer is closed so the GTK main loop stays
/// asleep.
pub fn join_drawers_when<M: Send + 'static>(
    name: &str,
    open: std::sync::Arc<std::sync::atomic::AtomicBool>,
    tx: &async_channel::Sender<M>,
    msg: fn() -> M,
) -> Option<drawers::Listener> {
    let tx = tx.clone();
    drawers::listen(name, move || {
        if open.load(std::sync::atomic::Ordering::Acquire) {
            let _ = tx.send_blocking(msg());
        }
    })
    .inspect_err(|e| eprintln!("{name}: one drawer at a time is off: {e}"))
    .ok()
}

/// Calls `f` on SIGTERM and SIGINT (a logout, an upgrade, Ctrl+C), on the
/// main loop. Pass a closure that ends in `Drawer::quit` or `Drawer::exit`,
/// so the mouse binds go back to the compositor.
pub fn on_terminate(f: impl Fn() + 'static) {
    let f = Rc::new(f);
    for signal in [libc::SIGTERM, libc::SIGINT] {
        let f = f.clone();
        glib_unix::unix_signal_add_local(signal, move || {
            f();
            glib::ControlFlow::Break
        });
    }
}

/// Hands every message on `rx` to `f`, on the main loop, holding `keep`
/// (the drawers listener, a watch) for as long as it runs.
pub fn run_loop<M: 'static, K: 'static>(
    rx: async_channel::Receiver<M>,
    keep: K,
    f: impl Fn(M) + 'static,
) {
    glib::spawn_future_local(async move {
        let _keep = keep;
        while let Ok(msg) = rx.recv().await {
            f(msg);
        }
    });
}

/// Watches files that may not exist yet, may be replaced by a rename (an
/// editor's save) or may be symlinks into a dotfiles checkout (stow), and
/// calls `f` once a burst of changes settles. Keep the returned monitors.
pub fn watch_files(
    paths: impl IntoIterator<Item = PathBuf>,
    f: impl Fn() + 'static,
) -> Vec<gio::FileMonitor> {
    let mut watched: Vec<(PathBuf, Vec<std::ffi::OsString>)> = vec![];
    let mut add = |file: &Path| {
        let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
            return;
        };
        match watched.iter_mut().find(|(d, _)| d == dir) {
            Some((_, names)) => names.push(name.to_owned()),
            None => watched.push((dir.to_owned(), vec![name.to_owned()])),
        }
    };
    for p in paths {
        add(&p);
        // A stowed file changes where it points to, not where it is.
        if let Ok(target) = std::fs::canonicalize(&p)
            && target != p
        {
            add(&target);
        }
    }
    let f: Rc<dyn Fn()> = Rc::new(f);
    let pending = Rc::new(Cell::new(false));
    let mut monitors = vec![];
    for (dir, names) in watched {
        let Ok(m) = gio::File::for_path(&dir)
            .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        else {
            continue;
        };
        let (f, pending) = (f.clone(), pending.clone());
        m.connect_changed(move |_, a, b, _| {
            let ours = [Some(a), b]
                .into_iter()
                .flatten()
                .filter_map(|file| file.basename())
                .any(|n| names.iter().any(|w| w == n.as_os_str()));
            if !ours || pending.replace(true) {
                return;
            }
            let (f, pending) = (f.clone(), pending.clone());
            glib::timeout_add_local_once(Duration::from_millis(150), move || {
                pending.set(false);
                f();
            });
        });
        monitors.push(m);
    }
    monitors
}

type ConfigListener = Box<dyn Fn(&crate::config::Config) -> bool>;

struct ConfigWatch {
    path: PathBuf,
    _monitors: Vec<gio::FileMonitor>,
    listeners: Vec<ConfigListener>,
}

thread_local! {
    static CONFIG_WATCH: RefCell<Option<ConfigWatch>> = const { RefCell::new(None) };
}

/// Watches `config.toml` once per process and notifies every live listener
/// with the freshly loaded config. A listener returns `false` to unsubscribe
/// (for example once its weak reference is gone).
pub(crate) fn watch_config(listener: impl Fn(&crate::config::Config) -> bool + 'static) {
    let Some(cfg_path) = crate::config::config_path() else {
        return;
    };
    CONFIG_WATCH.with(|slot| {
        let mut guard = slot.borrow_mut();
        let needs_new = guard.as_ref().is_none_or(|w| w.path != cfg_path);
        if needs_new {
            if let Some(parent) = cfg_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let monitors = watch_files(vec![cfg_path.clone()], || {
                let cfg = crate::config::Config::load();
                CONFIG_WATCH.with(|slot| {
                    let mut guard = slot.borrow_mut();
                    let Some(w) = guard.as_mut() else { return };
                    let mut listeners = std::mem::take(&mut w.listeners);
                    drop(guard);
                    listeners.retain(|f| f(&cfg));
                    let mut guard = slot.borrow_mut();
                    if let Some(w) = guard.as_mut() {
                        listeners.append(&mut w.listeners);
                        w.listeners = listeners;
                        if w.listeners.is_empty() {
                            *guard = None;
                        }
                    }
                });
            });
            let mut listeners = guard.take().map(|w| w.listeners).unwrap_or_default();
            listeners.push(Box::new(listener));
            *guard = Some(ConfigWatch {
                path: cfg_path,
                _monitors: monitors,
                listeners,
            });
        } else if let Some(w) = guard.as_mut() {
            w.listeners.push(Box::new(listener));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_not_asked_by_tests() {
        assert!(!version_flag("bar-anchor", "0"));
    }
}
