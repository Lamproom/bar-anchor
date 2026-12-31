//! Mouse presses anywhere on screen, without taking them.
//!
//! A drawer that closes on an outside click used to cover the whole monitor
//! to see that click, so the click never reached what was under it, and a
//! click on another monitor was never seen at all. Hyprland and Roadbed can
//! report a press and still deliver it: on Hyprland, while a drawer is open,
//! [`watch`] binds the mouse buttons to a non-consuming event and listens for
//! it on the event socket (removed when [`Presses`] is dropped). On Roadbed,
//! [`watch`] subscribes to `EventStream` and reads `RoadbedPointerPress`
//! events directly with no binds.
//!
//! sway and niri have no such event, so [`watch`] returns `None` there and
//! the drawer keeps its monitor-wide surface.

use crate::{hypr, ipc};
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// One press, in Hyprland's layout coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    pub x: f64,
    pub y: f64,
}

/// What [`watch_events`] reports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Event {
    Press(Press),
    /// No more presses will be reported: the event socket closed, or the
    /// binds could not be made again after a reload.
    Lost,
}

/// Watching for presses. Dropping it stops the stream and removes any Hyprland binds.
#[derive(Debug)]
pub struct Presses {
    inner: Inner,
    events: UnixStream,
}

#[derive(Debug)]
enum Inner {
    Hyprland(Arc<Binds>),
    Roadbed(Arc<RoadbedWatch>),
}

#[derive(Debug)]
struct RoadbedWatch {
    closed: AtomicBool,
    lost: AtomicBool,
}

impl Presses {
    /// Stops watching and waits until Hyprland has removed any binds, at most
    /// 800 ms. For a process about to exit: dropping Hyprland binds does it on
    /// a thread, which the exit would stop, leaving the binds in Hyprland.
    pub fn close(self) {
        drop(self);
        settle(ipc::TIMEOUT);
    }

    /// Whether the reports have stopped on their own.
    #[cfg_attr(not(feature = "gtk"), allow(dead_code))]
    pub(crate) fn lost(&self) -> bool {
        match &self.inner {
            Inner::Hyprland(binds) => binds.lost.load(Ordering::SeqCst),
            Inner::Roadbed(watch) => watch.lost.load(Ordering::SeqCst),
        }
    }
}

impl Drop for Presses {
    fn drop(&mut self) {
        match &self.inner {
            Inner::Hyprland(binds) => {
                binds.closed.store(true, Ordering::SeqCst);
                let _ = self.events.shutdown(std::net::Shutdown::Both);
                let (binds, busy) = (binds.clone(), Busy::new());
                // The compositor may be busy; closing must not wait for it.
                std::thread::spawn(move || {
                    binds.remove();
                    drop(busy);
                });
            }
            Inner::Roadbed(watch) => {
                watch.closed.store(true, Ordering::SeqCst);
                let _ = self.events.shutdown(std::net::Shutdown::Both);
            }
        }
    }
}

/// Bind work this process has under way, so an exit can wait for it.
static BUSY: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counts as work under way until dropped.
pub(crate) struct Busy(());

impl Busy {
    pub(crate) fn new() -> Busy {
        *locked(&BUSY.0) += 1;
        Busy(())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        *locked(&BUSY.0) -= 1;
        BUSY.1.notify_all();
    }
}

/// Waits until no bind work is under way; `false` when `limit` came first.
pub(crate) fn settle(limit: Duration) -> bool {
    let (_n, r) = BUSY
        .1
        .wait_timeout_while(locked(&BUSY.0), limit, |n| *n > 0)
        .unwrap_or_else(PoisonError::into_inner);
    !r.timed_out()
}

/// One opening's binds in Hyprland.
#[derive(Debug)]
struct Binds {
    socket: PathBuf,
    name: String,
    id: String,
    /// The drawer is done with them: they are not to be made again.
    closed: AtomicBool,
    lost: AtomicBool,
}

impl Binds {
    /// Makes them, replacing any of this name.
    fn make(&self) -> Option<()> {
        let _one = one_at_a_time();
        if self.closed.load(Ordering::SeqCst) {
            return None;
        }
        // Hyprland before `submap_universal` may refuse it.
        for submaps in [true, false] {
            let code = bind_code(&self.name, &self.id, submaps);
            match hypr::query_at(&self.socket, &format!("eval {code}")) {
                Ok(r) if r.trim() == "ok" => return Some(()),
                // Hyprland before the Lua config (0.55) has no eval.
                Ok(_) => {}
                // It may still get to it.
                Err(_) => break,
            }
        }
        self.unbind();
        None
    }

    fn remove(&self) {
        let _one = one_at_a_time();
        self.unbind();
    }

    fn unbind(&self) {
        let code = unbind_code(&self.name, &self.id);
        let _ = hypr::query_at(&self.socket, &format!("eval {code}"));
    }
}

/// Held around each change to the binds, so a late rebind can neither undo
/// an unbind nor replace the binds of a newer opening.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    locked(&ONE)
}

/// Starts reporting every mouse press to `on_press`, on a background thread,
/// until the returned [`Presses`] is dropped. `name` is the drawer's
/// layer-shell namespace. `None` when the compositor can't report presses.
pub fn watch(name: &str, on_press: impl Fn(Press) + Send + 'static) -> Option<Presses> {
    watch_events(name, move |e| {
        if let Event::Press(p) = e {
            on_press(p);
        }
    })
}

pub(crate) fn watch_events(
    name: &str,
    on_event: impl Fn(Event) + Send + 'static,
) -> Option<Presses> {
    let c = crate::active_candidate()?;
    match c.name {
        crate::HYPRLAND => {
            let name = scoped(name, crate::runtime_override().as_deref());
            watch_at(&c.socket, name, on_event)
        }
        crate::ROADBED => watch_roadbed_at(&c.socket, on_event),
        _ => None,
    }
}

fn watch_roadbed_at(socket: &Path, on_event: impl Fn(Event) + Send + 'static) -> Option<Presses> {
    let events = crate::niri::event_stream_at(socket).ok()?;
    let reader = events.try_clone().ok()?;
    let watch = Arc::new(RoadbedWatch {
        closed: AtomicBool::new(false),
        lost: AtomicBool::new(false),
    });
    let w = watch.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(reader).split(b'\n') {
            let Ok(line) = line else { break };
            if w.closed.load(Ordering::SeqCst) {
                break;
            }
            let text = String::from_utf8_lossy(&line);
            let trimmed = text.trim();
            if trimmed.starts_with("{\"Err\":") {
                break;
            }
            if let Some(p) = parse_roadbed_press(trimmed) {
                on_event(Event::Press(p));
            }
        }
        if !w.closed.load(Ordering::SeqCst) {
            w.lost.store(true, Ordering::SeqCst);
            on_event(Event::Lost);
        }
    });
    Some(Presses {
        inner: Inner::Roadbed(watch),
        events,
    })
}

fn watch_at(
    socket: &Path,
    name: String,
    on_event: impl Fn(Event) + Send + 'static,
) -> Option<Presses> {
    let events = ipc::Timed::connect(&socket.with_file_name(".socket2.sock"), ipc::TIMEOUT)
        .and_then(ipc::Timed::into_stream)
        .ok()?;
    let reader = events.try_clone().ok()?;
    // A drawer that closes and opens again can have its old binds removed
    // after its new ones are made; the id keeps that from taking both.
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let binds = Arc::new(Binds {
        socket: socket.to_owned(),
        name,
        id: format!(
            "{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ),
        closed: AtomicBool::new(false),
        lost: AtomicBool::new(false),
    });
    binds.make()?;
    let b = binds.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(reader).split(b'\n') {
            let Ok(line) = line else { break };
            if b.closed.load(Ordering::SeqCst) {
                break;
            }
            let line = String::from_utf8_lossy(&line);
            if let Some(p) = parse(&line, &b.name) {
                on_event(Event::Press(p));
            } else if line.starts_with("configreloaded>>") && b.make().is_none() {
                // A reload drops every bind made at run time.
                break;
            }
        }
        if !b.closed.load(Ordering::SeqCst) {
            b.lost.store(true, Ordering::SeqCst);
            on_event(Event::Lost);
        }
    });
    Some(Presses {
        inner: Inner::Hyprland(binds),
        events,
    })
}

/// The name binds and press events go by: the drawer's, safe to put in Lua,
/// plus a hash of `BAR_ANCHOR_RUNTIME_DIR` when that is set, so a development
/// drawer neither clears the installed one's binds nor hears its presses.
fn scoped(name: &str, runtime: Option<&std::path::Path>) -> String {
    let name: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_".contains(*c))
        .collect();
    match runtime {
        Some(dir) => {
            let mut h: u32 = 0x811c_9dc5;
            for b in dir.as_os_str().as_encoded_bytes() {
                h = (h ^ *b as u32).wrapping_mul(0x0100_0193);
            }
            format!("{name}-{h:08x}")
        }
        None => name,
    }
}

/// The table in Hyprland's Lua state that holds one drawer's binds.
fn table(name: &str) -> String {
    format!("_G[\"__bar_anchor_{name}\"]")
}

/// Removes one opening's binds, and only those: `hl.unbind` goes by key and
/// would take the user's own mouse binds with it.
fn unbind_code(name: &str, id: &str) -> String {
    let t = table(name);
    format!("if {t} and {t}.id==\"{id}\" then {} end", clear_code(&t))
}

fn clear_code(t: &str) -> String {
    format!("for _,b in ipairs({t}) do pcall(function() b:remove() end) end {t}=nil")
}

/// Binds the mouse buttons, replacing any a crashed drawer left behind. The
/// bind reads the cursor itself, so a drawer that is slow to look still
/// learns where the press was. With `submaps` it also works while a submap is
/// active.
fn bind_code(name: &str, id: &str, submaps: bool) -> String {
    let t = table(name);
    let submaps = if submaps {
        "submap_universal=true, "
    } else {
        ""
    };
    format!(
        "if {t} then {} end {t}={{id=\"{id}\"}} for _,k in ipairs({{272,273,274}}) do \
         table.insert({t}, hl.bind(\"mouse:\"..k, function() \
         local c=hl.get_cursor_pos() \
         if c then hl.dispatch(hl.dsp.event(\"bar-anchor-press {name} \"..c.x..\" \"..c.y)) end end, \
         {{non_consuming=true, ignore_mods=true, transparent=true, {submaps}description=\"bar-anchor: a press outside closes {name}\"}})) end",
        clear_code(&t)
    )
}

/// A press out of one line of the event socket.
fn parse(line: &str, name: &str) -> Option<Press> {
    let mut w = line
        .strip_prefix("custom>>bar-anchor-press ")?
        .split_ascii_whitespace();
    if w.next()? != name {
        return None;
    }
    Some(Press {
        x: w.next()?.parse().ok()?,
        y: w.next()?.parse().ok()?,
    })
}

/// A press out of one line of Roadbed's `EventStream`.
fn parse_roadbed_press(line: &str) -> Option<Press> {
    if !line.contains("\"RoadbedPointerPress\"") {
        return None;
    }
    #[derive(serde::Deserialize)]
    struct Wrapper {
        #[serde(rename = "RoadbedPointerPress")]
        press: Payload,
    }
    #[derive(serde::Deserialize)]
    struct Payload {
        x: f64,
        y: f64,
        #[serde(default)]
        #[allow(dead_code)]
        button: u32,
    }
    let parsed: Wrapper = serde_json::from_str(line).ok()?;
    (parsed.press.x.is_finite() && parsed.press.y.is_finite()).then_some(Press {
        x: parsed.press.x,
        y: parsed.press.y,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    #[test]
    fn reads_its_own_presses() {
        let p = parse("custom>>bar-anchor-press tannoy 2000.5 -40", "tannoy");
        assert_eq!(
            p,
            Some(Press {
                x: 2000.5,
                y: -40.0
            })
        );
        assert_eq!(
            parse("custom>>bar-anchor-press waybill 1 2", "tannoy"),
            None
        );
        assert_eq!(parse("custom>>bar-anchor-press tannoy 1", "tannoy"), None);
        assert_eq!(parse("custom>>something else", "tannoy"), None);
        assert_eq!(parse("workspace>>2", "tannoy"), None);
    }

    #[test]
    fn a_moved_runtime_dir_has_its_own_binds() {
        use std::path::Path;
        assert_eq!(scoped("tan\"noy", None), "tannoy");
        let dev = scoped("tannoy", Some(Path::new("/tmp/dev")));
        assert!(dev.starts_with("tannoy-"));
        assert_ne!(dev, scoped("tannoy", Some(Path::new("/tmp/other"))));
        assert_eq!(parse("custom>>bar-anchor-press tannoy 1 2", &dev), None);
    }

    #[test]
    fn unbinds_only_its_own_table() {
        let code = unbind_code("tannoy", "12-3");
        assert!(code.contains("__bar_anchor_tannoy"));
        assert!(code.contains("12-3"));
        assert!(!code.contains("hl.unbind"));
    }

    /// Both run inside the user's Hyprland, so any change is on purpose.
    #[test]
    fn the_lua_it_sends() {
        assert_eq!(
            unbind_code("tannoy", "12-3"),
            "if _G[\"__bar_anchor_tannoy\"] and _G[\"__bar_anchor_tannoy\"].id==\"12-3\" then \
             for _,b in ipairs(_G[\"__bar_anchor_tannoy\"]) do pcall(function() b:remove() end) end \
             _G[\"__bar_anchor_tannoy\"]=nil end"
        );
        let code = |submaps| bind_code("tannoy", "12-3", submaps);
        assert_eq!(
            code(true),
            "if _G[\"__bar_anchor_tannoy\"] then \
             for _,b in ipairs(_G[\"__bar_anchor_tannoy\"]) do pcall(function() b:remove() end) end \
             _G[\"__bar_anchor_tannoy\"]=nil end \
             _G[\"__bar_anchor_tannoy\"]={id=\"12-3\"} for _,k in ipairs({272,273,274}) do \
             table.insert(_G[\"__bar_anchor_tannoy\"], hl.bind(\"mouse:\"..k, function() \
             local c=hl.get_cursor_pos() \
             if c then hl.dispatch(hl.dsp.event(\"bar-anchor-press tannoy \"..c.x..\" \"..c.y)) end end, \
             {non_consuming=true, ignore_mods=true, transparent=true, submap_universal=true, \
             description=\"bar-anchor: a press outside closes tannoy\"})) end"
        );
        assert_eq!(
            code(false),
            code(true).replace("submap_universal=true, ", "")
        );
    }

    /// A Hyprland that answers `eval` with `reply`, after `delay`.
    struct Fake {
        dir: Scratch,
        log: Arc<Mutex<Vec<String>>>,
        events: mpsc::Receiver<UnixStream>,
        /// The binds' lock and the count of work are the whole process's, so
        /// a slow fake would hold up another test.
        _alone: MutexGuard<'static, ()>,
    }

    fn alone() -> MutexGuard<'static, ()> {
        static ALONE: Mutex<()> = Mutex::new(());
        locked(&ALONE)
    }

    impl Fake {
        fn new(
            delay: Duration,
            reply: impl Fn(usize, &str) -> &'static str + Send + 'static,
        ) -> Fake {
            let _alone = alone();
            let dir = Scratch::new("hypr");
            let log = Arc::new(Mutex::new(vec![]));
            let cmds = UnixListener::bind(dir.join(".socket.sock")).unwrap();
            let events = UnixListener::bind(dir.join(".socket2.sock")).unwrap();
            let l = log.clone();
            std::thread::spawn(move || {
                for (n, s) in cmds.incoming().enumerate() {
                    let mut s = s.unwrap();
                    let mut buf = [0; 4096];
                    let n_read = s.read(&mut buf).unwrap_or(0);
                    if n_read == 0 {
                        continue;
                    }
                    let cmd = String::from_utf8_lossy(&buf[..n_read]).into_owned();
                    std::thread::sleep(delay);
                    let r = reply(n, &cmd);
                    locked(&l).push(cmd);
                    let _ = s.write_all(r.as_bytes());
                }
            });
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                for s in events.incoming() {
                    if tx.send(s.unwrap()).is_err() {
                        break;
                    }
                }
            });
            Fake {
                dir,
                log,
                events: rx,
                _alone,
            }
        }

        fn ok() -> Fake {
            Fake::new(Duration::ZERO, |_, _| "ok")
        }

        fn watch(&self) -> (Option<Presses>, mpsc::Receiver<Event>) {
            let (tx, rx) = mpsc::channel();
            let p = watch_at(&self.dir.join(".socket.sock"), "drawer".into(), move |e| {
                let _ = tx.send(e);
            });
            (p, rx)
        }

        fn events(&self) -> UnixStream {
            self.events.recv_timeout(WAIT).unwrap()
        }

        /// `bind <id>` and `unbind <id>`, in the order they came.
        fn log(&self) -> Vec<String> {
            let id = |c: &str, key: &str| {
                let rest = &c[c.find(key).unwrap() + key.len()..];
                rest[..rest.find('"').unwrap()].to_owned()
            };
            locked(&self.log)
                .iter()
                .map(|c| match c.contains("hl.bind") {
                    true => format!("bind {}", id(c, "{id=\"")),
                    false => format!("unbind {}", id(c, ".id==\"")),
                })
                .collect()
        }

        fn until(&self, what: impl Fn(&[String]) -> bool) -> Vec<String> {
            let end = std::time::Instant::now() + WAIT;
            loop {
                let l = self.log();
                if what(&l) || std::time::Instant::now() > end {
                    assert!(what(&l), "{l:?}");
                    return l;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn reports_presses_until_dropped() {
        let f = Fake::ok();
        let (p, rx) = f.watch();
        let p = p.unwrap();
        let mut ev = f.events();
        ev.write_all(b"workspace>>2\ncustom>>bar-anchor-press drawer 3 4.5\n")
            .unwrap();
        assert_eq!(
            rx.recv_timeout(WAIT),
            Ok(Event::Press(Press { x: 3.0, y: 4.5 }))
        );
        assert!(!p.lost());
        drop(p);
        let l = f.until(|l| l.len() == 2);
        assert_eq!(l[1], format!("un{}", l[0]));
        // Its own closing is not a loss.
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn close_waits_for_a_slow_unbind() {
        let f = Fake::new(Duration::from_millis(60), |_, _| "ok");
        let (p, _rx) = f.watch();
        p.unwrap().close();
        assert_eq!(f.log().len(), 2);
    }

    #[test]
    fn settling_covers_a_drop_already_under_way() {
        let f = Fake::new(Duration::from_millis(60), |_, _| "ok");
        let (p, _rx) = f.watch();
        drop(p);
        settle(WAIT);
        assert_eq!(f.log().len(), 2);
    }

    #[test]
    fn settling_gives_up() {
        let _alone = alone();
        let _busy = Busy::new();
        let start = std::time::Instant::now();
        assert!(!settle(Duration::from_millis(50)));
        assert!(start.elapsed() < WAIT);
    }

    #[test]
    fn a_reload_binds_again() {
        let f = Fake::ok();
        let (_p, _rx) = f.watch();
        f.events().write_all(b"configreloaded>>\n").unwrap();
        let l = f.until(|l| l.len() == 2);
        assert!(l[0] == l[1] && l[0].starts_with("bind "), "{l:?}");
    }

    #[test]
    fn a_reload_that_refuses_the_binds_is_a_loss() {
        let f = Fake::new(Duration::ZERO, |_, c| {
            static BINDS: AtomicU64 = AtomicU64::new(0);
            let again = c.contains("hl.bind") && BINDS.fetch_add(1, Ordering::SeqCst) > 0;
            if again { "error" } else { "ok" }
        });
        let (p, rx) = f.watch();
        f.events().write_all(b"configreloaded>>\n").unwrap();
        assert_eq!(rx.recv_timeout(WAIT), Ok(Event::Lost));
        assert!(p.unwrap().lost());
        assert!(f.log().last().unwrap().starts_with("unbind"));
    }

    #[test]
    fn the_event_socket_closing_is_a_loss() {
        let f = Fake::ok();
        let (p, rx) = f.watch();
        drop(f.events());
        assert_eq!(rx.recv_timeout(WAIT), Ok(Event::Lost));
        assert!(p.unwrap().lost());
    }

    #[test]
    fn a_compositor_without_eval_reports_nothing() {
        let f = Fake::new(Duration::ZERO, |_, _| "unknown request");
        assert!(f.watch().0.is_none());
        // Whatever part of it ran is taken back.
        assert!(f.log().last().unwrap().starts_with("unbind"));
    }

    #[test]
    fn a_compositor_without_submap_universal_still_reports() {
        let f = Fake::new(Duration::ZERO, |_, c| {
            if c.contains("submap_universal") {
                "error: unknown option"
            } else {
                "ok"
            }
        });
        assert!(f.watch().0.is_some());
    }

    #[test]
    fn a_bind_that_took_too_long_is_taken_back() {
        let f = Fake::new(ipc::TIMEOUT + Duration::from_millis(100), |_, _| "ok");
        assert!(f.watch().0.is_none());
        let l = f.until(|l| l.len() == 2);
        assert_eq!(l[1], format!("un{}", l[0]));
    }

    #[test]
    fn a_reload_read_after_closing_does_not_bind() {
        let f = Fake::ok();
        let (hold, held) = mpsc::channel::<()>();
        let (seen, saw) = mpsc::channel();
        let held = Mutex::new(held);
        let p = watch_at(&f.dir.join(".socket.sock"), "drawer".into(), move |_| {
            let _ = seen.send(());
            let _ = locked(&held).recv();
        })
        .unwrap();
        // The reload is buffered while the press is being handled.
        f.events()
            .write_all(b"custom>>bar-anchor-press drawer 1 1\nconfigreloaded>>\n")
            .unwrap();
        saw.recv_timeout(WAIT).unwrap();
        drop(p);
        f.until(|l| l.len() == 2);
        // It opens again meanwhile.
        let (_p2, _rx) = f.watch();
        drop(hold);
        std::thread::sleep(Duration::from_millis(100));
        let l = f.log();
        assert_eq!(l.len(), 3, "{l:?}");
        assert_ne!(l[0], l[2]);
    }

    #[test]
    fn parses_roadbed_pointer_press_lines() {
        assert_eq!(
            parse_roadbed_press(r#"{"RoadbedPointerPress":{"x":2710.5,"y":1412.0,"button":272}}"#),
            Some(Press {
                x: 2710.5,
                y: 1412.0
            })
        );
        assert_eq!(parse_roadbed_press(r#"{"Ok":"Handled"}"#), None);
        assert_eq!(
            parse_roadbed_press(r#"{"WorkspacesChanged":{"workspaces":[]}}"#),
            None
        );
        assert_eq!(
            parse_roadbed_press(r#"{"RoadbedPointerPress":{"x":"bad","y":1.0,"button":272}}"#),
            None
        );
    }

    #[test]
    fn watches_roadbed_event_stream_and_handles_drop_disconnect_and_err() {
        // Normal press streaming and clean shutdown without Event::Lost.
        let dir = Scratch::new("rb-press");
        let sock = dir.join("roadbed.wayland-1.1.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let (ev_tx, ev_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut req = String::new();
            BufReader::new(s.try_clone().unwrap())
                .read_line(&mut req)
                .unwrap();
            assert_eq!(req, "\"EventStream\"\n");
            s.write_all(b"{\"Ok\":\"Handled\"}\n").unwrap();
            s.write_all(b"{\"WorkspacesChanged\":{\"workspaces\":[]}}\n")
                .unwrap();
            s.write_all(b"{\"RoadbedPointerPress\":{\"x\":3000.5,\"y\":250.0,\"button\":272}}\n")
                .unwrap();
            let _ = ev_tx.send(s);
        });
        let (tx, rx) = mpsc::channel();
        let p = watch_roadbed_at(&sock, move |e| {
            let _ = tx.send(e);
        })
        .unwrap();
        let _keep = ev_rx.recv_timeout(WAIT).unwrap();
        server.join().unwrap();
        assert_eq!(
            rx.recv_timeout(WAIT),
            Ok(Event::Press(Press {
                x: 3000.5,
                y: 250.0
            }))
        );
        assert!(!p.lost());
        drop(p);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());

        // Server closing the stream emits Event::Lost.
        let sock_disc = dir.join("roadbed-disc.sock");
        let l_disc = UnixListener::bind(&sock_disc).unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l_disc.accept().unwrap();
            let mut req = String::new();
            BufReader::new(s.try_clone().unwrap())
                .read_line(&mut req)
                .unwrap();
            let _ = s.write_all(b"{\"Ok\":\"Handled\"}\n");
        });
        let (tx, rx) = mpsc::channel();
        let p = watch_roadbed_at(&sock_disc, move |e| {
            let _ = tx.send(e);
        })
        .unwrap();
        assert_eq!(rx.recv_timeout(WAIT), Ok(Event::Lost));
        assert!(p.lost());

        // {"Err":...} reply emits Event::Lost.
        let sock_err = dir.join("roadbed-err.sock");
        let l_err = UnixListener::bind(&sock_err).unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l_err.accept().unwrap();
            let mut req = String::new();
            BufReader::new(s.try_clone().unwrap())
                .read_line(&mut req)
                .unwrap();
            let _ = s.write_all(b"{\"Err\":\"stream disabled\"}\n");
        });
        let (tx, rx) = mpsc::channel();
        let p = watch_roadbed_at(&sock_err, move |e| {
            let _ = tx.send(e);
        })
        .unwrap();
        assert_eq!(rx.recv_timeout(WAIT), Ok(Event::Lost));
        assert!(p.lost());
    }
}
