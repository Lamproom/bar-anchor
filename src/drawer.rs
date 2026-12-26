//! The drawer itself: the layer-shell window, the [`Stage`] that places the
//! panel, the [`Spring`] it opens with, the click-outside watch, and the
//! rules every drawer follows for opening and closing.
//!
//! - Opening tells other drawers to close and plays the panel in from the
//!   bar's side; opening again (a second `show`) only re-renders.
//! - Work that only matters while the drawer is open ([`Drawer::every`])
//!   runs only while it is open.
//! - The app's daemon hears whether the drawer is open ([`Presence`]), again
//!   after it reconnects.
//! - Every way out ([`Drawer::quit`], [`Drawer::exit`], a SIGTERM through
//!   `boot::on_terminate`) gives the mouse binds back to the compositor
//!   first, or they outlive the process.
//!
//! ```ignore
//! let d = Drawer::new(app, &panel, Options::new("tannoy", "Tannoy"));
//! d.on_close(move |_| { /* forget per-open state */ });
//! d.every(Duration::from_millis(250), move || { /* move a clock */ });
//! // On a toggle from the bar:
//! match d.toggle(true) {
//!     ToggleAction::Hide => { d.close(Close::Asked); }
//!     ToggleAction::Open | ToggleAction::Switch => { d.open(anchor, |_| render()); }
//!     ToggleAction::Ignore => {}
//! }
//! ```

use crate::motion::{Motion, Spring};
use crate::outside::Outside;
use crate::stage::Stage;
use crate::{Anchor, drawers};
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4_layer_shell::{Edge as LsEdge, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// Backdrop scrim policy for one drawer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scrim {
    /// Follow `~/.config/bar-anchor/config.toml` (`scrim = "off" | "subtle" | "strong"`).
    #[default]
    Auto,
    Off,
    Subtle,
    Strong,
}

fn resolve_scrim(opt: Scrim, suite: crate::config::ScrimMode) -> crate::config::ScrimMode {
    match opt {
        Scrim::Auto => suite,
        Scrim::Off => crate::config::ScrimMode::Off,
        Scrim::Subtle => crate::config::ScrimMode::Subtle,
        Scrim::Strong => crate::config::ScrimMode::Strong,
    }
}

/// How a drawer is built.
#[derive(Debug, Clone)]
pub struct Options {
    /// The layer namespace, the drawers name, and the window's CSS class.
    pub name: &'static str,
    /// The window title (what a plain window shows).
    pub title: &'static str,
    /// A layer surface over the desktop. Off, it is a plain window (a
    /// compositor without layer-shell, a development run, screenshots).
    pub layer: bool,
    /// The plain window's size.
    pub plain_size: (i32, i32),
    /// Whether opening closes the other apps' drawers (off for isolated
    /// development runs and screenshots).
    pub join_drawers: bool,
    /// The panel's width, its most height as a share of the screen, and the
    /// gap it keeps from the bar.
    pub width: f64,
    pub max_height: f64,
    pub gap: f64,
    /// Backdrop scrim behind the panel when open on a layer surface.
    pub scrim: Scrim,
}

impl Options {
    pub fn new(name: &'static str, title: &'static str) -> Options {
        Options {
            name,
            title,
            layer: layer_shell_available(),
            plain_size: (480, 640),
            join_drawers: true,
            width: 420.0,
            max_height: 0.8,
            gap: 8.0,
            scrim: Scrim::Auto,
        }
    }
}

/// Whether this is an open from closed or a repeat while open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening {
    Fresh,
    Again,
}

/// Why the drawer closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    /// A click outside the panel.
    Outside,
    /// The keyboard (Esc).
    Escape,
    /// Another app's drawer opened.
    OtherDrawer,
    /// The app asked: a toggle, a hide request, a finished action.
    Asked,
}

/// What a toggle from the bar does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleAction {
    /// Close it.
    Hide,
    /// Open it.
    Open,
    /// It is open on another view: show the one asked for.
    Switch,
    /// The press that closed it (a click outside, on the bar icon) also
    /// toggled; leave it closed.
    Ignore,
}

/// The toggle rule every drawer follows. `same_view` is whether the toggle
/// asks for the view already shown (always true for a drawer with one view);
/// `swallowed` is whether the bar press already closed the drawer.
///
/// - Open, same view: close. Open, another view: switch to it.
/// - Closed by that same press: stay closed, unless it asks for another view.
/// - Closed: open.
pub fn toggle_action(open: bool, same_view: bool, swallowed: bool) -> ToggleAction {
    match (open, same_view) {
        (true, true) => ToggleAction::Hide,
        (true, false) => ToggleAction::Switch,
        (false, true) if swallowed => ToggleAction::Ignore,
        (false, _) => ToggleAction::Open,
    }
}

/// The monitor with this connector name (`DP-3`).
pub fn find_monitor(connector: &str) -> Option<gdk::Monitor> {
    let display = gdk::Display::default()?;
    let monitors = display.monitors();
    (0..monitors.n_items())
        .filter_map(|i| monitors.item(i).and_downcast::<gdk::Monitor>())
        .find(|m| m.connector().as_deref() == Some(connector))
}

/// Whether the drawer can be a layer surface: a Wayland display whose
/// compositor speaks wlr-layer-shell. Asking a non-Wayland display trips a
/// GTK assertion, so the backend is checked first.
pub fn layer_shell_available() -> bool {
    gdk::Display::default().is_some_and(|d| d.type_().name() == "GdkWaylandDisplay")
        && gtk4_layer_shell::is_supported()
}

/// Tells the app's daemon whether the drawer is open, off the UI thread and
/// in order. The daemon may restart while the drawer is open; call
/// [`Presence::reconnected`] when the link comes back and it hears again.
pub struct Presence {
    tx: mpsc::Sender<bool>,
    last: Cell<bool>,
}

impl Presence {
    pub fn new(send: impl Fn(bool) + Send + 'static) -> Presence {
        let (tx, rx) = mpsc::channel::<bool>();
        std::thread::spawn(move || {
            for open in rx {
                send(open);
            }
        });
        Presence {
            tx,
            last: Cell::new(false),
        }
    }

    pub fn set(&self, open: bool) {
        self.last.set(open);
        let _ = self.tx.send(open);
    }

    /// Says "open" again when it is: a daemon that just came back thinks
    /// nothing is.
    pub fn reconnected(&self) {
        if self.last.get() {
            let _ = self.tx.send(true);
        }
    }
}

struct Ticker {
    period: Duration,
    f: Rc<dyn Fn()>,
    source: Option<glib::SourceId>,
}

struct IdleExit {
    app: glib::WeakRef<gtk::Application>,
    default_timeout: Duration,
    can_exit: Rc<dyn Fn() -> bool>,
    source: Option<glib::SourceId>,
}

type Hook<T> = RefCell<Vec<Rc<dyn Fn(T)>>>;

/// One drawer: build it once at startup, then [`open`](Drawer::open) and
/// [`close`](Drawer::close) it.
pub struct Drawer {
    window: gtk::ApplicationWindow,
    outside: Option<Rc<Outside>>,
    stage: Stage,
    spring: Spring,
    options: Options,
    base_width: Cell<f64>,
    max_height: Cell<f64>,
    gap: Cell<f64>,
    scrim: Cell<Scrim>,
    config: RefCell<crate::config::Config>,
    open: Cell<bool>,
    open_flag: Arc<AtomicBool>,
    idle_exit: RefCell<Option<IdleExit>>,
    trim_source: RefCell<Option<glib::SourceId>>,
    on_close: Hook<Close>,
    on_hidden: Hook<()>,
    tickers: RefCell<Vec<Ticker>>,
    presence: RefCell<Option<Presence>>,
}

impl Drop for Drawer {
    fn drop(&mut self) {
        self.cancel_idle_exit();
        self.cancel_trim();
    }
}

impl Drawer {
    /// Builds the window around `panel` (an empty layer surface over the
    /// whole monitor, the panel placed next to the bar) and wires the stage,
    /// the spring and the click-outside watch to [`close`](Drawer::close).
    pub fn new(
        app: &gtk::Application,
        panel: &impl IsA<gtk::Widget>,
        options: Options,
    ) -> Rc<Drawer> {
        let cfg = crate::config::Config::load();
        let eff_w = cfg.effective_width(options.width);
        let window = gtk::ApplicationWindow::new(app);
        window.set_decorated(false);
        window.set_title(Some(options.title));
        if options.layer {
            window.init_layer_shell();
            window.set_layer(Layer::Overlay);
            window.set_namespace(Some(options.name));
            for e in [LsEdge::Top, LsEdge::Bottom, LsEdge::Left, LsEdge::Right] {
                window.set_anchor(e, true);
            }
            window.set_exclusive_zone(0);
        } else {
            let plain_w = options.plain_size.0.max(eff_w.ceil() as i32 + 48);
            window.set_default_size(plain_w, options.plain_size.1);
        }
        let spring = Spring::new(panel, Motion::PANEL);
        let stage = Stage::new(&spring, eff_w, options.max_height, options.gap);
        window.set_child(Some(&stage));
        let outside = options.layer.then(|| Outside::new(&window, options.name));
        let base_width = Cell::new(options.width);
        let max_height = Cell::new(options.max_height);
        let gap = Cell::new(options.gap);
        let scrim = Cell::new(options.scrim);
        let d = Rc::new(Drawer {
            window,
            outside,
            stage,
            spring,
            options,
            base_width,
            max_height,
            gap,
            scrim,
            config: RefCell::new(cfg),
            open: Cell::new(false),
            open_flag: Arc::new(AtomicBool::new(false)),
            idle_exit: RefCell::new(None),
            trim_source: RefCell::new(None),
            on_close: RefCell::new(vec![]),
            on_hidden: RefCell::new(vec![]),
            tickers: RefCell::new(vec![]),
            presence: RefCell::new(None),
        });
        let w = Rc::downgrade(&d);
        crate::boot::watch_config(move |cfg| {
            let Some(d) = w.upgrade() else {
                return false;
            };
            d.reload_config(cfg);
            true
        });
        let w = Rc::downgrade(&d);
        d.stage.connect_outside(move || {
            if let Some(d) = w.upgrade() {
                d.close(Close::Outside);
            }
        });
        if let Some(o) = &d.outside {
            let w = Rc::downgrade(&d);
            o.connect(move || {
                if let Some(d) = w.upgrade() {
                    d.close(Close::Outside);
                }
            });
        }
        let w = Rc::downgrade(&d);
        d.stage.connect_placed(move |(x, y)| {
            if let Some(d) = w.upgrade() {
                d.spring.set_origin(x, y);
                if let Some(o) = &d.outside {
                    o.placed(d.stage.rect());
                }
            }
        });
        d
    }

    pub fn window(&self) -> &gtk::ApplicationWindow {
        &self.window
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn spring(&self) -> &Spring {
        &self.spring
    }

    /// The click-outside watch, on a layer surface.
    pub fn outside(&self) -> Option<&Rc<Outside>> {
        self.outside.as_ref()
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Shared open state for background listeners (such as
    /// [`crate::boot::join_drawers_when`]).
    pub fn open_flag(&self) -> Arc<AtomicBool> {
        self.open_flag.clone()
    }

    /// Exits `app` after the drawer stays hidden past the configured
    /// `idle_exit_secs` (or `default_timeout` when unset; `Some(0)` disables).
    /// `can_exit` is checked when the timer fires; returning `false` re-arms
    /// it. Do not capture a strong `Rc<Drawer>` inside `can_exit`.
    pub fn enable_idle_exit(
        self: &Rc<Self>,
        app: &gtk::Application,
        default_timeout: Duration,
        can_exit: impl Fn() -> bool + 'static,
    ) {
        self.cancel_idle_exit();
        self.config.borrow_mut().idle_exit_secs = crate::config::Config::load().idle_exit_secs;
        *self.idle_exit.borrow_mut() = Some(IdleExit {
            app: app.downgrade(),
            default_timeout,
            can_exit: Rc::new(can_exit),
            source: None,
        });
        if !self.open.get() {
            self.arm_idle_exit();
        }
    }

    fn cancel_idle_exit(&self) {
        if let Some(state) = self.idle_exit.borrow_mut().as_mut()
            && let Some(src) = state.source.take()
        {
            src.remove();
        }
    }

    fn arm_idle_exit(self: &Rc<Self>) {
        self.cancel_idle_exit();
        if self.open.get() {
            return;
        }
        let Some(default_timeout) = self.idle_exit.borrow().as_ref().map(|s| s.default_timeout)
        else {
            return;
        };
        let Some(timeout) = self.config.borrow().effective_idle_exit(default_timeout) else {
            return;
        };
        // GLib timeouts take milliseconds in u32.
        let timeout = timeout.min(Duration::from_millis(u32::MAX.into()));
        let w = Rc::downgrade(self);
        let src = glib::timeout_add_local_once(timeout, move || {
            let Some(d) = w.upgrade() else { return };
            let (app, can_exit) = {
                let mut slot = d.idle_exit.borrow_mut();
                let Some(state) = slot.as_mut() else {
                    return;
                };
                // Already firing; clear handle without calling remove().
                state.source = None;
                (state.app.upgrade(), state.can_exit.clone())
            };
            if d.open.get() {
                return;
            }
            let Some(app) = app else { return };
            if can_exit() {
                d.quit(&app);
            } else {
                d.arm_idle_exit();
            }
        });
        if let Some(state) = self.idle_exit.borrow_mut().as_mut() {
            state.source = Some(src);
        } else {
            src.remove();
        }
    }

    fn cancel_trim(&self) {
        if let Some(src) = self.trim_source.borrow_mut().take() {
            src.remove();
        }
    }

    fn schedule_trim(self: &Rc<Self>) {
        self.cancel_trim();
        #[cfg(target_env = "gnu")]
        {
            if self.open.get() {
                return;
            }
            let w = Rc::downgrade(self);
            let src = glib::timeout_add_local_once(Duration::from_secs(10), move || {
                let Some(d) = w.upgrade() else { return };
                // Already firing; clear handle without calling remove().
                d.trim_source.borrow_mut().take();
                if !d.open.get() {
                    unsafe {
                        libc::malloc_trim(0);
                    }
                }
            });
            *self.trim_source.borrow_mut() = Some(src);
        }
    }

    /// Changes the panel's width, height share and gap (a config reload).
    /// Applies suite-wide auto-width scaling to `width`.
    pub fn set_geometry(&self, width: f64, max_height: f64, gap: f64) {
        self.base_width.set(width);
        self.max_height.set(max_height);
        self.gap.set(gap);
        let eff_w = self.config.borrow().effective_width(width);
        self.stage.set_geometry(eff_w, max_height, gap);
    }

    /// Overrides the drawer's backdrop scrim policy at runtime.
    pub fn set_scrim(&self, scrim: Scrim) {
        self.scrim.set(scrim);
        self.sync_scrim(self.open.get());
    }

    /// The panel width currently handed to [`Stage`] after suite auto-width scaling.
    pub fn effective_width(&self) -> f64 {
        self.config.borrow().effective_width(self.base_width.get())
    }

    fn reload_config(self: &Rc<Self>, cfg: &crate::config::Config) {
        let eff_w = cfg.effective_width(self.base_width.get());
        let scale = cfg.scale;
        *self.config.borrow_mut() = cfg.clone();
        self.stage
            .set_geometry(eff_w, self.max_height.get(), self.gap.get());
        self.sync_scrim(self.open.get());
        crate::look::sync_scale_classes(&self.window, scale);
        if self.idle_exit.borrow().is_some() {
            self.arm_idle_exit();
        }
    }

    fn sync_scrim(&self, open: bool) {
        self.window.remove_css_class("scrim");
        self.window.remove_css_class("scrim-strong");
        if !open || !self.options.layer {
            return;
        }
        match resolve_scrim(self.scrim.get(), self.config.borrow().scrim) {
            crate::config::ScrimMode::Off => {}
            crate::config::ScrimMode::Subtle => {
                self.window.add_css_class("scrim");
            }
            crate::config::ScrimMode::Strong => {
                self.window.add_css_class("scrim");
                self.window.add_css_class("scrim-strong");
            }
        }
    }

    /// Who hears whether the drawer is open.
    pub fn set_presence(&self, p: Presence) {
        p.set(self.open.get());
        *self.presence.borrow_mut() = Some(p);
    }

    /// The daemon link came back: tell it again that the drawer is open.
    pub fn reconnected(&self) {
        if let Some(p) = self.presence.borrow().as_ref() {
            p.reconnected();
        }
    }

    /// Opens at `anchor` (or shows it again there). `render` builds the
    /// content before the window maps, so the first frame is complete.
    pub fn open(self: &Rc<Self>, anchor: Option<Anchor>, render: impl FnOnce(Opening)) -> Opening {
        self.cancel_idle_exit();
        self.cancel_trim();
        if let Some(o) = &self.outside {
            o.opened();
        }
        if let Some(m) = anchor
            .as_ref()
            .and_then(|a| a.monitor.as_deref())
            .and_then(find_monitor)
        {
            self.window.set_monitor(Some(&m));
        }
        let edge = anchor.as_ref().filter(|a| !a.center).map(|a| a.edge);
        self.stage.set_anchor(anchor);
        let fresh = !self.open.replace(true);
        self.open_flag.store(true, Ordering::Release);
        let opening = if fresh {
            Opening::Fresh
        } else {
            Opening::Again
        };
        render(opening);
        self.sync_scrim(true);
        self.window.set_visible(true);
        self.window.present();
        // GTK focuses the first focusable widget on map; keys belong to the
        // drawer until the app focuses something itself.
        if fresh {
            GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
            let w = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(d) = w.upgrade() {
                    let entry = gtk::prelude::GtkWindowExt::focus(&d.window)
                        .is_some_and(|f| f.is::<gtk::Text>() || f.is::<gtk::Entry>());
                    if !entry {
                        GtkWindowExt::set_focus(&d.window, None::<&gtk::Widget>);
                    }
                }
            });
            if self.options.join_drawers {
                drawers::opened(self.options.name);
            }
            self.spring.set_motion(Motion::PANEL.from_bar(edge));
            self.spring.play_in(0);
            self.start_tickers();
            if let Some(p) = self.presence.borrow().as_ref() {
                p.set(true);
            }
        }
        opening
    }

    /// Whether a toggle from the bar should hide, open, switch or do
    /// nothing. Ask it once per toggle: when closed, it consumes the bar
    /// press that a click outside already acted on.
    pub fn toggle(&self, same_view: bool) -> ToggleAction {
        let open = self.open.get();
        let swallowed = !open && self.outside.as_ref().is_some_and(|o| o.swallow_toggle());
        toggle_action(open, same_view, swallowed)
    }

    /// Closes it. Returns false when it was already closed.
    pub fn close(self: &Rc<Self>, why: Close) -> bool {
        if !self.open.replace(false) {
            return false;
        }
        self.open_flag.store(false, Ordering::Release);
        if self.options.join_drawers {
            drawers::closed(self.options.name);
        }
        self.sync_scrim(false);
        if let Some(o) = &self.outside {
            o.closing();
        }
        self.stop_tickers();
        if let Some(p) = self.presence.borrow().as_ref() {
            p.set(false);
        }
        let hooks: Vec<_> = self.on_close.borrow().clone();
        for f in hooks {
            f(why);
        }
        let w = Rc::downgrade(self);
        self.spring.play_out(move || {
            if let Some(d) = w.upgrade()
                && !d.open.get()
            {
                d.window.set_visible(false);
                let hooks: Vec<_> = d.on_hidden.borrow().clone();
                for f in hooks {
                    f(());
                }
                if !d.open.get() {
                    d.arm_idle_exit();
                    d.schedule_trim();
                }
            }
        });
        true
    }

    /// Runs on every close, before the panel eases out: forget per-open
    /// state here.
    pub fn on_close(&self, f: impl Fn(Close) + 'static) {
        self.on_close.borrow_mut().push(Rc::new(f));
    }

    /// Runs once the panel is gone from the screen.
    pub fn on_hidden(&self, f: impl Fn() + 'static) {
        self.on_hidden.borrow_mut().push(Rc::new(move |()| f()));
    }

    /// Calls `f` every `period` while the drawer is open, and never while
    /// it is closed.
    pub fn every(self: &Rc<Self>, period: Duration, f: impl Fn() + 'static) {
        self.tickers.borrow_mut().push(Ticker {
            period,
            f: Rc::new(f),
            source: None,
        });
        if self.open.get() {
            self.start_tickers();
        }
    }

    fn start_tickers(&self) {
        for t in self.tickers.borrow_mut().iter_mut() {
            if t.source.is_none() {
                let f = t.f.clone();
                t.source = Some(glib::timeout_add_local(t.period, move || {
                    f();
                    glib::ControlFlow::Continue
                }));
            }
        }
    }

    fn stop_tickers(&self) {
        for t in self.tickers.borrow_mut().iter_mut() {
            if let Some(s) = t.source.take() {
                s.remove();
            }
        }
    }

    /// Gives the mouse binds back to the compositor. Every exit path calls
    /// it; [`quit`](Drawer::quit) and [`exit`](Drawer::exit) do.
    pub fn shutdown(&self) {
        self.cancel_idle_exit();
        self.cancel_trim();
        if let Some(o) = &self.outside {
            o.shutdown();
        }
    }

    /// Shuts down and quits the application.
    pub fn quit(&self, app: &gtk::Application) {
        self.shutdown();
        app.quit();
    }

    /// Shuts down and exits the process now.
    pub fn exit(&self, code: i32) -> ! {
        self.shutdown();
        std::process::exit(code)
    }

    /// Screenshot mode: after `delay` (for the content to arrive and draw),
    /// settles the motion, saves the panel to `out` as a PNG and quits.
    /// Open it first. Prints `<out> <w>x<h>` when saved.
    pub fn shoot(self: &Rc<Self>, out: PathBuf, delay: Duration, app: gtk::Application) {
        let d = self.clone();
        glib::timeout_add_local_once(delay, move || {
            d.spring.settle();
            // Take the first frame GTK has a picture of (clocks keep
            // invalidating it), trying for a few seconds.
            let tries = Rc::new(Cell::new(0));
            glib::timeout_add_local(Duration::from_millis(100), move || {
                let widget: gtk::Widget = d.spring.clone().upcast();
                let (w, h) = (widget.width(), widget.height());
                let paintable = gtk::WidgetPaintable::new(Some(&widget));
                let snapshot = gtk::Snapshot::new();
                paintable.snapshot(&snapshot, w as f64, h as f64);
                tries.set(tries.get() + 1);
                match (
                    snapshot.to_node(),
                    widget.native().and_then(|n| n.renderer()),
                ) {
                    (Some(node), Some(renderer)) => {
                        let tex = renderer.render_texture(&node, None);
                        match tex.save_to_png(&out) {
                            Ok(()) => println!("{} {w}x{h}", out.display()),
                            Err(e) => eprintln!("{}: {e}", d.options.name),
                        }
                    }
                    _ if tries.get() < 50 => return glib::ControlFlow::Continue,
                    _ => eprintln!("{}: nothing to draw ({w}x{h})", d.options.name),
                }
                d.quit(&app);
                glib::ControlFlow::Break
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toggle_rule() {
        use ToggleAction::*;
        // A drawer with one view.
        assert_eq!(toggle_action(true, true, false), Hide);
        assert_eq!(toggle_action(false, true, false), Open);
        assert_eq!(toggle_action(false, true, true), Ignore);
        // A drawer with views (a tab, day or month, the quick menu).
        assert_eq!(toggle_action(true, false, false), Switch);
        assert_eq!(toggle_action(false, false, true), Open);
        assert_eq!(toggle_action(false, false, false), Open);
    }

    #[test]
    fn presence_says_open_again_after_a_reconnect() {
        let (tx, rx) = mpsc::channel();
        let p = Presence::new(move |open| {
            let _ = tx.send(open);
        });
        p.reconnected();
        p.set(true);
        p.reconnected();
        p.set(false);
        p.reconnected();
        let got: Vec<bool> = (0..3)
            .map(|_| rx.recv_timeout(Duration::from_secs(2)).unwrap())
            .collect();
        assert_eq!(got, vec![true, true, false]);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn scrim_resolution_respects_auto_and_overrides() {
        use crate::config::ScrimMode;
        assert_eq!(resolve_scrim(Scrim::Auto, ScrimMode::Off), ScrimMode::Off);
        assert_eq!(
            resolve_scrim(Scrim::Auto, ScrimMode::Subtle),
            ScrimMode::Subtle
        );
        assert_eq!(
            resolve_scrim(Scrim::Auto, ScrimMode::Strong),
            ScrimMode::Strong
        );
        assert_eq!(resolve_scrim(Scrim::Off, ScrimMode::Strong), ScrimMode::Off);
        assert_eq!(
            resolve_scrim(Scrim::Subtle, ScrimMode::Off),
            ScrimMode::Subtle
        );
        assert_eq!(
            resolve_scrim(Scrim::Strong, ScrimMode::Off),
            ScrimMode::Strong
        );
    }
}
