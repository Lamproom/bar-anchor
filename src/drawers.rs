//! One drawer at a time, across apps.
//!
//! Each app's drawer process listens on a socket named after it in a shared
//! folder (`$XDG_RUNTIME_DIR/bar-anchor/drawers/<name>.sock`). When a drawer
//! opens it calls [`opened`], which writes `hide` to every other socket
//! there, so whatever drawer was open closes, whichever app it belongs to
//! and however this one was opened (a lamp, a key, the command line). There
//! is no list of apps: a new one joins by calling [`listen`] and [`opened`].
//!
//! The protocol is one line, `hide\n`, so an app in another language can
//! join with a few lines of its own (Signal Box does, in Go). A second line,
//! `opened <ns>\n`, says when the sender opened (nanoseconds since 1970): of
//! two drawers that open at the same moment, the one that opened last ignores
//! the other's `hide` and stays. The second line is optional: a receiver may
//! stop reading after `hide`, and a `hide` without a time always counts.
//!
//! A listener holds a lock on `<name>.lock` next to its socket. A socket
//! whose process is gone refuses the connection, and is removed by whoever
//! can take that lock.
//!
//! To avoid waking every idle drawer on each open, the currently open drawer
//! is recorded in `active` (plain trimmed `<name>`) serialized under a shared
//! blocking lock on `active.lock` (only local file ops under the lock, never
//! socket I/O). On [`opened`], the sender claims `active` under `active.lock`
//! and only contacts the previous owner, falling back to broadcasting across
//! `*.sock` (skipping the failed previous socket) when `active` is absent,
//! invalid, or unreachable. On [`closed`], the sender removes `active` under
//! `active.lock` only if its contents still equal `<name>`. Names `"active"`
//! and `"active.lock"` are reserved so no listener lock can collide with
//! `active.lock`.

use crate::ipc::Timed;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ACTIVE_FILE: &str = "active";
const ACTIVE_LOCK: &str = "active.lock";

/// Monotonic sequence so temp files for atomic `active` writes never collide
/// across threads in the same process.
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// How long a drawer gets to take the message before it is skipped.
const TIMEOUT: Duration = Duration::from_millis(300);

/// How long after `hide` the line with the time may come.
const SECOND_LINE: Duration = Duration::from_millis(50);

/// Two drawers this close opened at the same moment. Further apart, a `hide`
/// from an older opening means the clock was set, and it counts.
const SAME_MOMENT: Duration = Duration::from_secs(2);

/// The shared folder, or `None` without `XDG_RUNTIME_DIR`.
/// `BAR_ANCHOR_RUNTIME_DIR` moves it, for a development build that must leave
/// the installed drawers alone.
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = crate::runtime_override() {
        return Some(d.join("drawers"));
    }
    let rt = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(rt).join("bar-anchor").join("drawers"))
}

/// When each drawer of this process last opened, by socket.
static OPENED: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

/// When another drawer last told one of this process to hide.
static TOLD: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether another drawer opened after `t`.
#[cfg_attr(not(feature = "gtk"), allow(dead_code))]
pub(crate) fn told_since(t: Instant) -> bool {
    TOLD.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some_and(|told| told >= t)
}

/// Listening for other drawers. Dropping it removes the socket.
#[derive(Debug)]
pub struct Listener {
    path: PathBuf,
    /// The socket file's device and inode.
    file: (u64, u64),
    socket: UnixListener,
    stop: Arc<AtomicBool>,
    _lock: File,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Linux wakes `accept` here; elsewhere a connection does.
        let _ = socket2::SockRef::from(&self.socket).shutdown(std::net::Shutdown::Both);
        if identity(&self.path).is_some_and(|f| f == self.file) {
            let _ = Timed::connect(&self.path, TIMEOUT);
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::symlink_metadata(path).ok()?;
    Some((m.dev(), m.ino()))
}

/// Starts listening as `name` (the drawer's layer-shell namespace is a good
/// name). `on_hide` runs on a background thread each time another drawer
/// opens; send it to the UI thread from there. Keep the [`Listener`] for as
/// long as the drawer can open.
pub fn listen(name: &str, on_hide: impl Fn() + Send + 'static) -> std::io::Result<Listener> {
    let dir = dir().ok_or_else(|| Error::other("XDG_RUNTIME_DIR is not set"))?;
    listen_in(&dir, name, on_hide)
}

/// Tells every other drawer to close. Call it when this drawer opens; it
/// returns at once and does the work on a background thread.
pub fn opened(name: &str) {
    if !valid_name(name) {
        return;
    }
    let Some(dir) = dir() else { return };
    let (at, prev) = claim_active(&dir, name);
    let name = name.to_owned();
    std::thread::spawn(move || {
        notify_prev(&dir, &name, prev, at);
    });
}

/// Clears the shared `active` drawer marker if it currently names `name`.
pub fn closed(name: &str) {
    if !valid_name(name) {
        return;
    }
    let Some(dir) = dir() else { return };
    closed_in(&dir, name);
}

fn lock_active(dir: &Path) -> std::io::Result<File> {
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(ACTIVE_LOCK))?;
    f.lock()?;
    Ok(f)
}

/// Under `active.lock` (acquired before `OPENED`), records this drawer's open
/// time, reads the previously active drawer, and atomically records `name` as
/// active. Falls back to `prev = None` (broadcast, leaving `active` untouched)
/// if `active.lock` cannot be taken or `active` cannot be written.
fn claim_active(dir: &Path, name: &str) -> (u64, Option<String>) {
    let Ok(_guard) = lock_active(dir) else {
        let at = mark(dir, name);
        return (at, None);
    };
    let at = mark(dir, name);
    let prev = read_active(dir);
    if !write_active(dir, name) {
        return (at, None);
    }
    (at, prev)
}

fn closed_in(dir: &Path, name: &str) {
    if !valid_name(name) {
        return;
    }
    let Ok(_guard) = lock_active(dir) else {
        return;
    };
    clear_active(dir, name);
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name != ACTIVE_FILE
        && name != ACTIVE_LOCK
        && name.trim() == name
        && !name.contains(['/', '\\', '\0'])
        && !name.chars().any(char::is_control)
}

fn active_path(dir: &Path) -> PathBuf {
    dir.join(ACTIVE_FILE)
}

fn read_active(dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(active_path(dir)).ok()?;
    let name = raw.trim();
    valid_name(name).then(|| name.to_owned())
}

fn write_active(dir: &Path, name: &str) -> bool {
    if !valid_name(name) {
        return false;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{ACTIVE_FILE}.tmp.{}.{seq}", std::process::id()));
    let dst = active_path(dir);
    if std::fs::write(&tmp, format!("{name}\n")).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, &dst).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

fn clear_active(dir: &Path, name: &str) {
    if !valid_name(name) {
        return;
    }
    if read_active(dir).as_deref() == Some(name) {
        let _ = std::fs::remove_file(active_path(dir));
    }
}

fn socket(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.sock"))
}

/// Takes `<name>.lock`, or `None` when another process has it. The file
/// stays: removing it would let two processes lock two files of that name.
fn lock(sock: &Path) -> std::io::Result<Option<File>> {
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(sock.with_extension("lock"))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

pub(crate) fn listen_in(
    dir: &Path,
    name: &str,
    on_hide: impl Fn() + Send + 'static,
) -> std::io::Result<Listener> {
    if !valid_name(name) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            format!("invalid drawer name: {name:?}"),
        ));
    }
    std::fs::create_dir_all(dir)?;
    let path = socket(dir, name);
    let taken = || {
        Error::new(
            ErrorKind::AddrInUse,
            format!("another {name} drawer is listening on {}", path.display()),
        )
    };
    let live = || Timed::connect(&path, TIMEOUT).is_ok();
    if live() {
        return Err(taken());
    }
    // A drawer cleaning up this socket holds the lock for a moment.
    let until = Instant::now() + TIMEOUT;
    let lock = loop {
        if let Some(l) = lock(&path)? {
            break l;
        }
        if Instant::now() >= until {
            return Err(taken());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // A listener without the lock (an older build, another language).
    if live() {
        return Err(taken());
    }
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&path)?;
    let file = identity(&path).ok_or_else(|| Error::other("the socket is gone"))?;
    let stop = Arc::new(AtomicBool::new(false));
    let (accept, stopped, own) = (listener.try_clone()?, stop.clone(), path.clone());
    std::thread::spawn(move || {
        for conn in accept.incoming() {
            if stopped.load(Ordering::SeqCst) {
                break;
            }
            let Ok(conn) = conn else {
                // Out of file descriptors: accepting again at once would spin.
                std::thread::sleep(TIMEOUT / 10);
                continue;
            };
            if hides(&read_message(conn), opened_at(&own)) {
                *TOLD.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
                on_hide();
            }
        }
    });
    Ok(Listener {
        path,
        file,
        socket: listener,
        stop,
        _lock: lock,
    })
}

/// A message, as much of it as came in time. Never more than two short
/// lines, whatever the peer sends.
fn read_message(conn: UnixStream) -> Vec<u8> {
    let mut conn = Timed::new(conn, TIMEOUT);
    let mut buf = [0; 64];
    let mut n = 0;
    while n < buf.len() {
        match conn.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(m) => n += m,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        match buf[..n].iter().filter(|b| **b == b'\n').count() {
            0 => {}
            // Enough to act on; the time follows at once or not at all.
            1 => conn.at_most(SECOND_LINE),
            _ => break,
        }
    }
    buf[..n].to_vec()
}

/// Whether a message closes a drawer that itself opened at `own`.
fn hides(message: &[u8], own: Option<u64>) -> bool {
    let text = String::from_utf8_lossy(message);
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("hide") {
        return false;
    }
    let theirs = lines
        .next()
        .and_then(|l| l.trim().strip_prefix("opened ")?.parse::<u64>().ok());
    match (own, theirs) {
        (Some(own), Some(theirs)) => {
            own <= theirs || Duration::from_nanos(own - theirs) >= SAME_MOMENT
        }
        _ => true,
    }
}

fn opened_at(sock: &Path) -> Option<u64> {
    let all = OPENED.lock().unwrap_or_else(PoisonError::into_inner);
    all.get(sock).copied()
}

/// Notes that `name` opens now.
fn mark(dir: &Path, name: &str) -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    OPENED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(socket(dir, name), now);
    now
}

fn send_hide(path: &Path, at: u64) -> std::io::Result<()> {
    let mut s = Timed::connect(path, TIMEOUT)?;
    s.write_all(format!("hide\nopened {at}\n").as_bytes())
}

/// Sends `hide` to `prev` if it names a live socket other than `name`;
/// otherwise broadcasts to every other `*.sock` in `dir`, skipping a failed
/// `prev` socket so it is not dialed twice.
fn notify_prev(dir: &Path, name: &str, prev: Option<String>, at: u64) -> usize {
    let own = socket(dir, name);
    let mut skip: Option<PathBuf> = None;
    if let Some(active) = prev
        && active != name
    {
        let path = socket(dir, &active);
        match send_hide(&path, at) {
            Ok(()) => return 1,
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => remove_dead(&path),
            Err(_) => {}
        }
        skip = Some(path);
    }
    broadcast(dir, &own, skip.as_deref(), at)
}

/// Broadcasts `hide` to every drawer in `dir` except `own` and `skip`; returns
/// how many took it. Sockets nobody listens on are removed.
fn broadcast(dir: &Path, own: &Path, skip: Option<&Path>, at: u64) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut told = 0;
    for e in entries.flatten() {
        let path = e.path();
        if path == own
            || skip == Some(path.as_path())
            || path.extension().is_none_or(|x| x != "sock")
        {
            continue;
        }
        match send_hide(&path, at) {
            Ok(()) => told += 1,
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => remove_dead(&path),
            Err(_) => {}
        }
    }
    told
}

/// Exercises the same `active.lock` ordering as `opened()` using a caller-supplied
/// timestamp `at`.
#[cfg(test)]
fn tell(dir: &Path, name: &str, at: u64) -> usize {
    let prev = match lock_active(dir) {
        Ok(_guard) => {
            let prev = read_active(dir);
            if write_active(dir, name) { prev } else { None }
        }
        Err(_) => None,
    };
    notify_prev(dir, name, prev, at)
}

/// Removes a socket that refused a connection, unless its drawer is alive
/// after all: one between `bind` and `listen` refuses too.
fn remove_dead(path: &Path) {
    let Ok(Some(_lock)) = lock(path) else { return };
    if let Err(e) = Timed::connect(path, TIMEOUT)
        && e.kind() == ErrorKind::ConnectionRefused
    {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;
    use std::sync::mpsc;

    /// What `opened` does, without the thread.
    fn opened_in(dir: &Path, name: &str) -> usize {
        let (at, prev) = claim_active(dir, name);
        notify_prev(dir, name, prev, at)
    }

    fn hides_seen(rx: &mpsc::Receiver<()>) -> usize {
        std::thread::sleep(Duration::from_millis(150));
        rx.try_iter().count()
    }

    #[test]
    fn opening_one_hides_the_others_but_not_itself() {
        let dir = Scratch::new("others");
        let (tx, rx) = mpsc::channel();
        let mut keep = vec![];
        for name in ["tannoy", "roundhouse", "logbook"] {
            let tx = tx.clone();
            keep.push(listen_in(&dir, name, move || tx.send(name).unwrap()).unwrap());
        }
        for _ in 0..3 {
            assert_eq!(opened_in(&dir, "tannoy"), 2);
            let mut got: Vec<_> = (0..2)
                .map(|_| rx.recv_timeout(TIMEOUT * 3).unwrap())
                .collect();
            got.sort();
            assert_eq!(got, ["logbook", "roundhouse"]);
        }
        assert!(
            rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "tannoy hid itself"
        );
    }

    #[test]
    fn only_sockets_are_written_to() {
        let dir = Scratch::new("ext");
        let (tx, rx) = mpsc::channel();
        let _l = listen_in(&dir, "tannoy", move || tx.send(()).unwrap()).unwrap();
        let _other = UnixListener::bind(dir.join("other.old")).unwrap();
        assert_eq!(opened_in(&dir, "waybill"), 1);
        assert_eq!(hides_seen(&rx), 1);
    }

    #[test]
    fn a_dead_drawer_is_cleaned_up() {
        let dir = Scratch::new("dead");
        // A socket file left by a process that is gone.
        drop(UnixListener::bind(socket(&dir, "tablet")).unwrap());
        assert!(socket(&dir, "tablet").exists());
        assert_eq!(opened_in(&dir, "waybill"), 0);
        assert!(!socket(&dir, "tablet").exists());
    }

    #[test]
    fn a_drawer_that_is_starting_is_left_alone() {
        let dir = Scratch::new("starting");
        // Bound, not listening yet, and it has the lock.
        drop(UnixListener::bind(socket(&dir, "tablet")).unwrap());
        let held = lock(&socket(&dir, "tablet")).unwrap().unwrap();
        assert_eq!(opened_in(&dir, "waybill"), 0);
        assert!(socket(&dir, "tablet").exists());
        drop(held);
        assert_eq!(opened_in(&dir, "waybill"), 0);
        assert!(!socket(&dir, "tablet").exists());
    }

    #[test]
    fn a_crashed_drawer_s_socket_is_taken_over() {
        let dir = Scratch::new("crashed");
        drop(UnixListener::bind(socket(&dir, "tablet")).unwrap());
        let (tx, rx) = mpsc::channel();
        let _l = listen_in(&dir, "tablet", move || tx.send(()).unwrap()).unwrap();
        assert_eq!(opened_in(&dir, "waybill"), 1);
        assert_eq!(hides_seen(&rx), 1);
    }

    #[test]
    fn a_second_listener_with_the_same_name_is_refused() {
        let dir = Scratch::new("twice");
        let _first = listen_in(&dir, "layover", || {}).unwrap();
        let err = listen_in(&dir, "layover", || {}).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::AddrInUse);
        // One that has not bound its socket yet, too.
        let _held = lock(&socket(&dir, "tannoy")).unwrap().unwrap();
        let err = listen_in(&dir, "tannoy", || {}).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::AddrInUse);
    }

    #[test]
    fn of_many_that_start_at_once_over_a_dead_socket_one_wins() {
        for round in 0..20 {
            let dir = Scratch::new("race");
            drop(UnixListener::bind(socket(&dir, "layover")).unwrap());
            let gate = std::sync::Barrier::new(4);
            let got: Vec<_> = std::thread::scope(|s| {
                let all: Vec<_> = (0..4)
                    .map(|_| {
                        s.spawn(|| {
                            gate.wait();
                            listen_in(&dir, "layover", || {}).ok()
                        })
                    })
                    .collect();
                all.into_iter().filter_map(|t| t.join().unwrap()).collect()
            });
            assert_eq!(got.len(), 1, "round {round}");
            assert_eq!(opened_in(&dir, "waybill"), 1, "round {round}");
        }
    }

    #[test]
    fn dropping_the_listener_removes_its_socket_and_stops() {
        let dir = Scratch::new("drop");
        let (tx, rx) = mpsc::channel();
        let l = listen_in(&dir, "timetable", move || tx.send(()).unwrap()).unwrap();
        assert!(socket(&dir, "timetable").exists());
        drop(l);
        assert!(!socket(&dir, "timetable").exists());
        // The thread ends, and the sender it held with it.
        assert_eq!(
            rx.recv_timeout(TIMEOUT * 3),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        listen_in(&dir, "timetable", || {}).unwrap();
    }

    #[test]
    fn dropping_the_listener_leaves_another_s_socket() {
        let dir = Scratch::new("replaced");
        let l = listen_in(&dir, "timetable", || {}).unwrap();
        // Something without the lock took the name.
        std::fs::rename(socket(&dir, "timetable"), dir.join("old")).unwrap();
        let _other = UnixListener::bind(socket(&dir, "timetable")).unwrap();
        drop(l);
        assert!(socket(&dir, "timetable").exists());
    }

    #[test]
    fn no_folder_means_nobody_to_tell() {
        let dir = Scratch::new("none");
        assert_eq!(opened_in(&dir.join("missing"), "tannoy"), 0);
    }

    #[test]
    fn a_bad_peer_does_not_hold_up_the_rest() {
        let dir = Scratch::new("bad");
        let (tx, rx) = mpsc::channel();
        let _l = listen_in(&dir, "tablet", move || tx.send(()).unwrap()).unwrap();
        let connect = || UnixStream::connect(socket(&dir, "tablet")).unwrap();
        // One that never stops, one that drips.
        let mut endless = connect();
        std::thread::spawn(move || while endless.write_all(&[b'x'; 4096]).is_ok() {});
        let mut drip = connect();
        std::thread::spawn(move || {
            while drip.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        std::thread::sleep(Duration::from_millis(20));
        let start = Instant::now();
        connect().write_all(b"hide\n").unwrap();
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_message_is_read_whole_and_no_further() {
        let read = |parts: &[&str], close: bool| {
            let (a, mut b) = UnixStream::pair().unwrap();
            for p in parts {
                b.write_all(p.as_bytes()).unwrap();
            }
            let keep = (!close).then_some(b);
            let start = Instant::now();
            let m = String::from_utf8(read_message(a)).unwrap();
            drop(keep);
            (m, start.elapsed())
        };
        assert_eq!(read(&["hide\n"], true).0, "hide\n");
        assert_eq!(read(&["hide"], true).0, "hide");
        let (m, t) = read(&["hide\n", "opened 12\n"], false);
        assert_eq!(m, "hide\nopened 12\n");
        assert!(t < SECOND_LINE, "waited for nothing");
        // An old peer that keeps its end open costs the short wait only.
        let (m, t) = read(&["hide\n"], false);
        assert_eq!(m, "hide\n");
        assert!(t < TIMEOUT);
        assert_eq!(read(&[&"x".repeat(500)], false).0.len(), 64);
    }

    #[test]
    fn the_one_that_opened_last_stays() {
        let t = 1_000_000_000_000;
        assert!(hides(b"hide\n", None));
        assert!(hides(b"hide\n", Some(t)), "an older app sends no time");
        assert!(hides(b"hide", None));
        assert!(hides(b"hide\nopened 1000000000001\n", Some(t)));
        assert!(!hides(b"hide\nopened 999999999999\n", Some(t)));
        assert!(hides(b"hide\nopened 999999999999\n", None));
        // Not the same moment: the clock was set back.
        assert!(hides(b"hide\nopened 1\n", Some(t)));
        assert!(hides(b"hide\nopened soon\n", Some(t)));
        assert!(!hides(b"show\n", None));
        assert!(!hides(b"", None));
    }

    #[test]
    fn of_two_that_open_at_once_one_stays() {
        for _ in 0..10 {
            let dir = Scratch::new("both");
            let (atx, a) = mpsc::channel();
            let (btx, b) = mpsc::channel();
            let _a = listen_in(&dir, "a", move || atx.send(()).unwrap()).unwrap();
            let _b = listen_in(&dir, "b", move || btx.send(()).unwrap()).unwrap();
            // Both are up before either has told the other.
            let (at, bt) = (mark(&dir, "a"), mark(&dir, "b"));
            assert_ne!(at, bt);
            tell(&dir, "a", at);
            tell(&dir, "b", bt);
            assert_eq!((hides_seen(&a), hides_seen(&b)), (1, 0));
        }
    }

    #[test]
    fn being_told_is_remembered() {
        let dir = Scratch::new("told");
        let (tx, rx) = mpsc::channel();
        let _l = listen_in(&dir, "a", move || tx.send(()).unwrap()).unwrap();
        let before = Instant::now();
        opened_in(&dir, "b");
        rx.recv_timeout(TIMEOUT * 3).unwrap();
        assert!(told_since(before));
        assert!(!told_since(Instant::now() + Duration::from_secs(60)));
    }

    #[test]
    fn active_file_targets_only_the_open_drawer_and_updates() {
        let dir = Scratch::new("active-fast");
        let (tx, rx) = mpsc::channel();
        let mut keep = vec![];
        for name in ["tannoy", "roundhouse", "logbook"] {
            let tx = tx.clone();
            keep.push(listen_in(&dir, name, move || tx.send(name).unwrap()).unwrap());
        }
        write_active(&dir, "roundhouse");
        assert_eq!(opened_in(&dir, "tannoy"), 1);
        assert_eq!(rx.recv_timeout(TIMEOUT * 3).unwrap(), "roundhouse");
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        assert_eq!(read_active(&dir).as_deref(), Some("tannoy"));
    }

    #[test]
    fn active_file_falls_back_on_dead_socket_or_invalid_name() {
        let dir = Scratch::new("active-fallback");
        let (tx, rx) = mpsc::channel();
        let mut keep = vec![];
        for name in ["tannoy", "roundhouse", "logbook"] {
            let tx = tx.clone();
            keep.push(listen_in(&dir, name, move || tx.send(name).unwrap()).unwrap());
        }

        // Dead active socket is removed and broadcast notifies the live ones.
        drop(UnixListener::bind(socket(&dir, "tablet")).unwrap());
        write_active(&dir, "tablet");
        assert_eq!(opened_in(&dir, "tannoy"), 2);
        let mut got: Vec<_> = (0..2)
            .map(|_| rx.recv_timeout(TIMEOUT * 3).unwrap())
            .collect();
        got.sort();
        assert_eq!(got, ["logbook", "roundhouse"]);
        assert!(!socket(&dir, "tablet").exists());
        assert_eq!(read_active(&dir).as_deref(), Some("tannoy"));

        // Invalid traversal content falls back to broadcast.
        std::fs::write(active_path(&dir), "../escape\n").unwrap();
        assert_eq!(read_active(&dir), None);
        assert_eq!(opened_in(&dir, "tannoy"), 2);
        let mut got: Vec<_> = (0..2)
            .map(|_| rx.recv_timeout(TIMEOUT * 3).unwrap())
            .collect();
        got.sort();
        assert_eq!(got, ["logbook", "roundhouse"]);
    }

    #[test]
    fn closed_removes_only_matching_active_name_and_validates_names() {
        let dir = Scratch::new("active-closed");
        write_active(&dir, "tannoy");
        closed_in(&dir, "roundhouse");
        assert_eq!(read_active(&dir).as_deref(), Some("tannoy"));
        closed_in(&dir, "tannoy");
        assert!(!active_path(&dir).exists());
        assert_eq!(read_active(&dir), None);

        for bad in [
            "",
            ".",
            "..",
            "active",
            "active.lock",
            " a ",
            "a/b",
            "a\\b",
            "a\0b",
            "a\nb",
        ] {
            assert!(!valid_name(bad), "expected {bad:?} to be rejected");
            assert_eq!(
                listen_in(&dir, bad, || {}).unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn concurrent_opens_while_one_is_active_leave_only_the_last() {
        for round in 0..10 {
            let dir = Scratch::new("active-race");
            let (atx, a) = mpsc::channel();
            let (btx, b) = mpsc::channel();
            let (ctx, c) = mpsc::channel();
            let _a = listen_in(&dir, "a", move || atx.send(()).unwrap()).unwrap();
            let _b = listen_in(&dir, "b", move || btx.send(()).unwrap()).unwrap();
            let _c = listen_in(&dir, "c", move || ctx.send(()).unwrap()).unwrap();
            opened_in(&dir, "a");
            assert_eq!(read_active(&dir).as_deref(), Some("a"));
            // Wait for `a`'s initial broadcast (since no `active` existed yet)
            // to drain before measuring the concurrent opens of `b` and `c`.
            assert_eq!(hides_seen(&b), 1, "round {round}: initial broadcast to b");
            assert_eq!(hides_seen(&c), 1, "round {round}: initial broadcast to c");

            let gate = std::sync::Barrier::new(2);
            let claims = std::thread::scope(|s| {
                let tb = s.spawn(|| {
                    gate.wait();
                    let (at, prev) = claim_active(&dir, "b");
                    ("b", at, prev)
                });
                let tc = s.spawn(|| {
                    gate.wait();
                    let (at, prev) = claim_active(&dir, "c");
                    ("c", at, prev)
                });
                [tb.join().unwrap(), tc.join().unwrap()]
            });

            // Order strictly by the serialized `active.lock` chain.
            let mut ordered = claims;
            if ordered[1].2.as_deref() == Some("a") {
                ordered.swap(0, 1);
            }
            let (first, first_at, first_prev) = &ordered[0];
            let (second, second_at, second_prev) = &ordered[1];
            assert_eq!(
                first_prev.as_deref(),
                Some("a"),
                "round {round}: first saw {first_prev:?}"
            );
            assert_eq!(
                second_prev.as_deref(),
                Some(*first),
                "round {round}: second saw {second_prev:?}"
            );
            assert_eq!(read_active(&dir).as_deref(), Some(*second));

            // Deliver second before first to simulate a slow worker thread:
            // `active` must not regress, and a late `closed` for `first` or `a`
            // must leave `second` intact.
            notify_prev(&dir, second, second_prev.clone(), *second_at);
            notify_prev(&dir, first, first_prev.clone(), *first_at);
            closed_in(&dir, "a");
            closed_in(&dir, first);
            assert_eq!(read_active(&dir).as_deref(), Some(*second));

            let (first_rx, second_rx) = if *first == "b" { (&b, &c) } else { (&c, &b) };
            assert_eq!(hides_seen(&a), 1, "round {round}: a must hide");
            assert_eq!(hides_seen(first_rx), 1, "round {round}: {first} must hide");
            assert_eq!(
                hides_seen(second_rx),
                0,
                "round {round}: {second} must stay open"
            );
        }
    }

    #[test]
    fn broadcast_skips_the_already_failed_previous_socket() {
        let dir = Scratch::new("active-skip");
        let (tx, rx) = mpsc::channel();
        let mut keep = vec![];
        for name in ["tannoy", "roundhouse", "logbook"] {
            let tx = tx.clone();
            keep.push(listen_in(&dir, name, move || tx.send(name).unwrap()).unwrap());
        }
        let own = socket(&dir, "tannoy");
        let skip = socket(&dir, "roundhouse");
        assert_eq!(broadcast(&dir, &own, Some(&skip), 1), 1);
        assert_eq!(rx.recv_timeout(TIMEOUT * 3).unwrap(), "logbook");
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    }
}
