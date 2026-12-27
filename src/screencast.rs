//! Whether the screen is being shared or recorded, on any compositor.
//!
//! [`watch`] follows two sources and reports every change:
//!
//! - PipeWire's graph (the `screencast` feature, Linux): a portal or
//!   compositor that casts the screen has a video source there. [`Graph`]
//!   tells those apart from cameras, which look much the same.
//! - Logbook's daemon, whose screen captures (`gpu-screen-recorder` and the
//!   like) never touch PipeWire's video graph.
//!
//! Nothing is polled. PipeWire going away is reported as
//! [`ScreencastState::Disconnected`], never as an idle screen: a privacy
//! lamp must not look healthy while it cannot see.
//!
//! ```ignore
//! let watch = bar_anchor::screencast::watch(move |u| {
//!     let _ = tx.send_blocking(Msg::Screen(u)); // on a worker thread
//! });
//! // Dropping `watch` stops it.
//! ```

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
#[cfg(unix)]
use std::{sync::Condvar, time::Duration};

// -------------------------------------------------------------- classifier

/// A PipeWire node's state, as its info event gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeState {
    /// Not heard yet, or one this crate does not know.
    #[default]
    Unknown,
    Error,
    Creating,
    Suspended,
    Idle,
    Running,
}

/// What the classifier needs to know of a node.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NodeInfo {
    /// `media.class`: `Video/Source`, `Stream/Input/Video`.
    pub class: String,
    /// `node.name`.
    pub name: String,
    /// `node.description`.
    pub description: String,
    /// `media.name`: the stream's own name.
    pub media_name: String,
    /// `media.role`.
    pub role: String,
    /// `device.api`.
    pub device_api: String,
    /// `device.id`: set on a node that belongs to a hardware device.
    pub device_id: Option<String>,
    /// `node.virtual` is `true`.
    pub is_virtual: bool,
    pub state: NodeState,
}

impl NodeInfo {
    pub fn from_props<'a>(props: impl IntoIterator<Item = (&'a str, &'a str)>) -> NodeInfo {
        let mut n = NodeInfo::default();
        n.apply(props);
        n
    }

    /// Takes over the properties given and keeps the rest.
    pub fn apply<'a>(&mut self, props: impl IntoIterator<Item = (&'a str, &'a str)>) {
        for (k, v) in props {
            match k {
                "media.class" => self.class = v.into(),
                "node.name" => self.name = v.into(),
                "node.description" => self.description = v.into(),
                "media.name" => self.media_name = v.into(),
                "media.role" => self.role = v.into(),
                "device.api" => self.device_api = v.into(),
                "device.id" => self.device_id = Some(v.to_owned()).filter(|v| !v.is_empty()),
                "node.virtual" => self.is_virtual = v == "true",
                _ => {}
            }
        }
    }

    /// Whether this is a camera or another capture device. A capture card
    /// sits in the graph for as long as it is plugged in.
    pub fn is_camera(&self) -> bool {
        ["v4l2", "libcamera"]
            .iter()
            .any(|api| self.device_api.eq_ignore_ascii_case(api))
            || self.name.starts_with("v4l2_input.")
            || self.name.starts_with("libcamera_input.")
            || self.role.eq_ignore_ascii_case("camera")
            || (self.device_id.is_some()
                && !self.is_virtual
                && self.class != "Video/Source/Virtual")
    }

    /// Whether this node can carry the screen.
    pub fn is_screen_source(&self) -> bool {
        !self.is_camera()
            && (matches!(self.class.as_str(), "Video/Source" | "Video/Source/Virtual")
                || self.is_cast_stream())
    }

    /// niri, GNOME and KDE set no `media.class` on their casts, so PipeWire
    /// calls them `Stream/Output/Video`, as it does a video player's output.
    /// The stream's name tells them apart: `niri-screen-cast-src`,
    /// `meta-screen-cast-src`, `kwin-screencast-DP-1`. A player's stream is
    /// named after what it plays, so "screencast" somewhere in the name only
    /// counts on a compositor's or portal's own node.
    fn is_cast_stream(&self) -> bool {
        // The class comes first: a call or recorder that takes the screen in
        // has the role `Screen` too.
        if self.class != "Stream/Output/Video" {
            return false;
        }
        if self.role.eq_ignore_ascii_case("screen") {
            return true;
        }
        let stream = self.media_name.to_ascii_lowercase();
        [
            "niri-screen-cast",
            "meta-screen-cast",
            "kwin-screencast",
            "mutter.screencast",
        ]
        .iter()
        .any(|p| stream.starts_with(p))
            || (self.is_compositor()
                && (stream.contains("screen-cast") || stream.contains("screencast")))
    }

    /// Whether the node is named after a compositor or a portal.
    fn is_compositor(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        matches!(name.as_str(), "niri" | "gnome-shell" | "kwin_wayland")
            || name.starts_with("xdg-desktop-portal-")
    }

    /// Whether this node takes video in: a call, a recorder.
    pub fn is_video_consumer(&self) -> bool {
        self.class == "Stream/Input/Video"
            || (self.class.starts_with("Video/Sink") && !self.is_camera())
    }

    /// Whether a node with these properties could matter here. One without
    /// a class may get it later.
    pub fn may_be_video(&self) -> bool {
        self.class.is_empty() || self.class.contains("Video")
    }

    fn label(&self, id: u32) -> String {
        [&self.name, &self.description, &self.media_name]
            .into_iter()
            .find(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("node {id}"))
    }
}

/// A link from one node's output to another's input, by node id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkInfo {
    pub output: u32,
    pub input: u32,
}

impl LinkInfo {
    pub fn from_props<'a>(props: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<LinkInfo> {
        let (mut output, mut input) = (None, None);
        for (k, v) in props {
            match k {
                "link.output.node" => output = v.parse().ok(),
                "link.input.node" => input = v.parse().ok(),
                _ => {}
            }
        }
        Some(LinkInfo {
            output: output?,
            input: input?,
        })
    }
}

/// Whether PipeWire carries the screen to something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreencastState {
    Inactive,
    Active {
        /// The casting nodes' names, sorted (`xdg-desktop-portal-hyprland`).
        sources: Vec<String>,
    },
    /// PipeWire cannot be asked, and why. The screen may be shared.
    Disconnected(String),
}

/// The nodes and links of PipeWire's graph, by global id.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    nodes: BTreeMap<u32, NodeInfo>,
    links: BTreeMap<u32, LinkInfo>,
}

impl Graph {
    pub fn insert_node(&mut self, id: u32, node: NodeInfo) {
        self.nodes.insert(id, node);
    }

    pub fn insert_link(&mut self, id: u32, link: LinkInfo) {
        self.links.insert(id, link);
    }

    /// Forgets the node or link with this id.
    pub fn remove(&mut self, id: u32) {
        self.nodes.remove(&id);
        self.links.remove(&id);
    }

    /// Active while a screen source runs or is linked to a consumer. A
    /// shared screen where nothing moves sends no frames and still counts.
    pub fn state(&self) -> ScreencastState {
        let mut sources: Vec<String> = self
            .nodes
            .iter()
            .filter(|(id, n)| {
                n.is_screen_source() && (n.state == NodeState::Running || self.is_watched(**id))
            })
            .map(|(id, n)| n.label(*id))
            .collect();
        sources.sort();
        sources.dedup();
        if sources.is_empty() {
            ScreencastState::Inactive
        } else {
            ScreencastState::Active { sources }
        }
    }

    fn is_watched(&self, id: u32) -> bool {
        self.links.values().any(|l| {
            l.output == id
                && self
                    .nodes
                    .get(&l.input)
                    .is_some_and(NodeInfo::is_video_consumer)
        })
    }
}

/// Reads whether Logbook records the screen from one of its snapshots: a
/// `{"event":"snapshot"}` line or the reply to `{"cmd":"snapshot"}`. `None`
/// for any other line. An audio-only meeting is not a screen capture, and
/// neither is one that has stopped and is being processed.
pub fn logbook_recording(line: &str) -> Option<bool> {
    #[derive(Deserialize)]
    struct Line {
        event: Option<String>,
        snapshot: Option<Snapshot>,
    }
    #[derive(Deserialize)]
    struct Snapshot {
        screen: Option<Screen>,
    }
    #[derive(Deserialize)]
    struct Screen {
        #[serde(default)]
        phase: String,
    }
    let line: Line = serde_json::from_str(line).ok()?;
    if line.event.is_some_and(|e| e != "snapshot") {
        return None;
    }
    Some(
        line.snapshot?
            .screen
            .is_some_and(|s| s.phase == "recording"),
    )
}

// ---------------------------------------------------------------- watching

/// What [`watch`] knows, sent whenever it changes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchUpdate {
    /// PipeWire answers. Without it `pw_active` says nothing.
    pub pw_connected: bool,
    pub pw_active: bool,
    /// The casting nodes' names.
    pub pw_sources: Vec<String>,
    /// Logbook records the screen. False too when there is no Logbook.
    pub logbook_active: bool,
    /// Why PipeWire does not answer. `None` with `pw_connected` false means
    /// it has not been heard from yet.
    pub error: Option<String>,
}

impl WatchUpdate {
    /// Whether the screen is known to be shared or recorded.
    pub fn is_active(&self) -> bool {
        self.pw_active || self.logbook_active
    }

    fn apply(&mut self, change: Change) {
        match change {
            Change::Pipewire(state) => {
                self.pw_connected = !matches!(state, ScreencastState::Disconnected(_));
                self.pw_active = matches!(state, ScreencastState::Active { .. });
                (self.pw_sources, self.error) = match state {
                    ScreencastState::Inactive => (vec![], None),
                    ScreencastState::Active { sources } => (sources, None),
                    ScreencastState::Disconnected(why) => (vec![], Some(why)),
                };
            }
            #[cfg(unix)]
            Change::Logbook(active) => self.logbook_active = active,
        }
    }
}

enum Change {
    Pipewire(ScreencastState),
    #[cfg(unix)]
    Logbook(bool),
}

/// Keeps a watch running. Dropping it stops the watch and waits for its
/// threads, so the callback is not called again afterward; the callback must
/// not wait for the thread that drops this. It may drop this itself.
#[must_use = "dropping the handle stops the watch"]
pub struct WatchHandle {
    stop: Arc<Stop>,
    threads: Vec<JoinHandle<()>>,
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.stop.stop();
        let here = std::thread::current().id();
        for t in self.threads.drain(..) {
            if t.thread().id() != here {
                let _ = t.join();
            }
        }
    }
}

/// Follows PipeWire's graph alone, reconnecting when it goes away. `send`
/// gets the state once it is known and after each change, on a thread of the
/// watch. Without the `screencast` feature, or off Linux, it gets one
/// [`ScreencastState::Disconnected`].
pub fn watch_pipewire(send: impl FnMut(ScreencastState) + Send + 'static) -> WatchHandle {
    let stop = Arc::new(Stop::default());
    let theirs = stop.clone();
    let thread = std::thread::spawn(move || follow_pipewire(&theirs, send));
    WatchHandle {
        stop,
        threads: vec![thread],
    }
}

/// Follows PipeWire and Logbook together. `send` gets every change, on a
/// thread of the watch.
pub fn watch(mut send: impl FnMut(WatchUpdate) + Send + 'static) -> WatchHandle {
    let stop = Arc::new(Stop::default());
    let (tx, rx) = mpsc::channel();
    let mut threads = vec![];
    #[cfg(unix)]
    {
        let (stop, tx) = (stop.clone(), tx.clone());
        threads.push(std::thread::spawn(move || {
            follow_logbook(&stop, logbook_socket, |active| {
                let _ = tx.send(Change::Logbook(active));
            });
        }));
    }
    let theirs = stop.clone();
    threads.push(std::thread::spawn(move || {
        follow_pipewire(&theirs, move |state| {
            let _ = tx.send(Change::Pipewire(state));
        });
    }));
    // The callback runs on a thread of its own, so one that is slow or drops
    // the handle never holds up the two above. It ends when both have.
    let theirs = stop.clone();
    threads.push(std::thread::spawn(move || {
        let mut now = WatchUpdate::default();
        for change in rx {
            if theirs.stopped() {
                return;
            }
            let before = now.clone();
            now.apply(change);
            if now != before {
                send(now.clone());
            }
        }
    }));
    WatchHandle { stop, threads }
}

/// Tells the threads of a watch to end, and wakes the ones that wait.
#[derive(Default)]
struct Stop {
    inner: Mutex<StopInner>,
    #[cfg(unix)]
    changed: Condvar,
}

#[derive(Default)]
struct StopInner {
    stopped: bool,
    #[cfg(unix)]
    next: u64,
    /// What gets a thread out of a read or a loop, while it is in one.
    #[cfg(unix)]
    wakers: BTreeMap<u64, Box<dyn FnOnce() + Send>>,
}

impl Stop {
    fn lock(&self) -> MutexGuard<'_, StopInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn stopped(&self) -> bool {
        self.lock().stopped
    }

    fn stop(&self) {
        let mut inner = self.lock();
        inner.stopped = true;
        #[cfg(unix)]
        {
            let wakers = std::mem::take(&mut inner.wakers);
            drop(inner);
            self.changed.notify_all();
            wakers.into_values().for_each(|wake| wake());
        }
    }

    /// Has `wake` called on stop, until the guard is dropped. `None` when
    /// it is stopped already.
    #[cfg(unix)]
    fn arm(&self, wake: impl FnOnce() + Send + 'static) -> Option<Armed<'_>> {
        let mut inner = self.lock();
        if inner.stopped {
            return None;
        }
        let id = inner.next;
        inner.next += 1;
        inner.wakers.insert(id, Box::new(wake));
        Some(Armed { stop: self, id })
    }

    /// Waits this long, or until stopped. Returns whether it is stopped.
    #[cfg(unix)]
    fn wait(&self, time: Duration) -> bool {
        self.changed
            .wait_timeout_while(self.lock(), time, |i| !i.stopped)
            .unwrap_or_else(|e| e.into_inner())
            .0
            .stopped
    }
}

#[cfg(unix)]
struct Armed<'a> {
    stop: &'a Stop,
    id: u64,
}

#[cfg(unix)]
impl Drop for Armed<'_> {
    fn drop(&mut self) {
        self.stop.lock().wakers.remove(&self.id);
    }
}

/// The waits between attempts to connect: each twice the last, to a cap.
#[cfg(unix)]
struct Backoff(Duration);

#[cfg(unix)]
impl Backoff {
    const FIRST: Duration = Duration::from_millis(250);
    const MAX: Duration = Duration::from_secs(5);

    fn new() -> Backoff {
        Backoff(Self::FIRST)
    }

    fn next(&mut self) -> Duration {
        let now = self.0;
        self.0 = (now * 2).min(Self::MAX);
        now
    }
}

// ----------------------------------------------------------------- logbook

#[cfg(unix)]
fn logbook_socket() -> Option<std::path::PathBuf> {
    let dir = |key| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
    };
    dir("LOGBOOK_RUNTIME_DIR")
        .or_else(|| dir("XDG_RUNTIME_DIR").map(|d| d.join("logbook")))
        .map(|d| d.join("logbook.sock"))
}

/// Reports Logbook's screen captures until stopped. No Logbook is no
/// capture, not an error.
#[cfg(unix)]
fn follow_logbook(
    stop: &Stop,
    socket: impl Fn() -> Option<std::path::PathBuf>,
    send: impl Fn(bool),
) {
    let mut backoff = Backoff::new();
    while !stop.stopped() {
        if let Some(path) = socket() {
            let mut heard = false;
            let _ = logbook_session(stop, &path, |active| {
                heard = true;
                send(active);
            });
            if heard {
                backoff = Backoff::new();
            }
        }
        send(false);
        if stop.wait(backoff.next()) {
            return;
        }
    }
}

/// Follows one connection until it ends.
///
/// It subscribes as a bar, not as a board: the daemon takes any board
/// subscriber for the drawer, sends it `toggle` and `show`, and does not
/// start the real drawer. A bar line has the class `screen` while there is a
/// capture, so a line that disagrees with what is known is when to ask for
/// the snapshot, which has the capture's phase. The two may go on
/// disagreeing, and a line comes every second, so it asks once for each time
/// the class comes or goes.
#[cfg(unix)]
fn logbook_session(
    stop: &Stop,
    path: &std::path::Path,
    mut send: impl FnMut(bool),
) -> std::io::Result<()> {
    use std::io::Write;
    #[derive(Deserialize)]
    struct Bar {
        #[serde(default)]
        class: Vec<String>,
    }
    let mut s = crate::ipc::Timed::connect(path, crate::ipc::TIMEOUT)?;
    s.write_all(b"{\"cmd\":\"subscribe\",\"kind\":\"bar\"}\n")?;
    let s = s.into_stream()?;
    let ours = s.try_clone()?;
    let Some(_armed) = stop.arm(move || {
        let _ = ours.shutdown(std::net::Shutdown::Both);
    }) else {
        return Ok(());
    };
    let mut lines = std::io::BufReader::new(s);
    let mut active = ask_logbook(path)?;
    send(active);
    let mut last_bar_screen = None;
    while let Some(line) = read_line(&mut lines)? {
        let Ok(bar) = serde_json::from_str::<Bar>(&line) else {
            continue;
        };
        let has_screen = bar.class.iter().any(|c| c == "screen");
        let changed = last_bar_screen.replace(has_screen) != Some(has_screen);
        if changed && has_screen != active {
            active = ask_logbook(path)?;
            send(active);
        }
    }
    Ok(())
}

#[cfg(unix)]
fn ask_logbook(path: &std::path::Path) -> std::io::Result<bool> {
    use std::io::{Error, ErrorKind, Write};
    let mut s = crate::ipc::Timed::connect(path, crate::ipc::TIMEOUT)?;
    s.write_all(b"{\"cmd\":\"snapshot\"}\n")?;
    read_line(&mut std::io::BufReader::new(s))?
        .and_then(|l| logbook_recording(&l))
        .ok_or_else(|| Error::from(ErrorKind::InvalidData))
}

/// One whole line, or `None` at the end or when it is longer than any reply.
#[cfg(unix)]
fn read_line(r: &mut impl std::io::BufRead) -> std::io::Result<Option<String>> {
    use std::io::{BufRead, Read};
    let mut line = String::new();
    r.take(crate::ipc::MAX_REPLY).read_line(&mut line)?;
    Ok(line.ends_with('\n').then_some(line))
}

// ---------------------------------------------------------------- pipewire

#[cfg(all(target_os = "linux", feature = "screencast"))]
use live::follow as follow_pipewire;

#[cfg(not(all(target_os = "linux", feature = "screencast")))]
fn follow_pipewire(_stop: &Stop, mut send: impl FnMut(ScreencastState)) {
    let why = if cfg!(target_os = "linux") {
        "built without the screencast feature"
    } else {
        "PipeWire is only watched on Linux"
    };
    send(ScreencastState::Disconnected(why.into()));
}

/// The graph as registry events on PipeWire's own loop. Video nodes are
/// bound for their info: the registry has neither a node's state nor
/// `device.api`, `node.virtual` and `media.name`.
#[cfg(all(target_os = "linux", feature = "screencast"))]
mod live {
    use super::{Backoff, Graph, LinkInfo, NodeInfo, NodeState, ScreencastState, Stop};
    use pipewire as pw;
    use pw::spa::utils::result::AsyncSeq;
    use pw::types::ObjectType;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;

    /// The callback, and what it was last told.
    struct Out<F> {
        send: RefCell<F>,
        last: RefCell<Option<ScreencastState>>,
    }

    impl<F: FnMut(ScreencastState)> Out<F> {
        fn say(&self, state: ScreencastState) {
            if self.last.borrow().as_ref() == Some(&state) {
                return;
            }
            *self.last.borrow_mut() = Some(state.clone());
            (self.send.borrow_mut())(state);
        }
    }

    #[derive(Default)]
    struct Live {
        /// A node is in it from its first info on: before that a camera
        /// can look like a screen.
        graph: RefCell<Graph>,
        /// Bound nodes and their listeners, kept alive. The listener goes
        /// first: dropping it takes its hook off a list inside the proxy,
        /// which the node's drop frees.
        bound: RefCell<HashMap<u32, (pw::node::NodeListener, pw::node::Node)>>,
        synced: Cell<bool>,
    }

    /// Follows PipeWire until stopped, reconnecting when it goes away.
    pub(super) fn follow(stop: &Stop, send: impl FnMut(ScreencastState) + 'static) {
        pw::init();
        let out = Rc::new(Out {
            send: RefCell::new(send),
            last: RefCell::new(None),
        });
        let mut backoff = Backoff::new();
        while !stop.stopped() {
            let live = Rc::new(Live::default());
            let why = session(stop, &live, &out)
                .unwrap_or_else(|e| format!("cannot connect to PipeWire: {e}"));
            if stop.stopped() {
                return;
            }
            if live.synced.get() {
                backoff = Backoff::new();
            }
            out.say(ScreencastState::Disconnected(why));
            if stop.wait(backoff.next()) {
                return;
            }
        }
    }

    /// Follows one connection until it ends, and returns why it did.
    fn session<F: FnMut(ScreencastState) + 'static>(
        stop: &Stop,
        live: &Rc<Live>,
        out: &Rc<Out<F>>,
    ) -> Result<String, pw::Error> {
        let main_loop = pw::main_loop::MainLoopRc::new(None)?;
        let context = pw::context::ContextRc::new(&main_loop, None)?;
        let core = context.connect_rc(None)?;
        let registry = core.get_registry_rc()?;
        let ended = Rc::new(RefCell::new(String::from("PipeWire went away")));

        let (wake, woken) = pw::channel::channel::<()>();
        let _woken = woken.attach(main_loop.loop_(), {
            let main_loop = main_loop.downgrade();
            move |()| {
                if let Some(l) = main_loop.upgrade() {
                    l.quit();
                }
            }
        });
        let Some(_armed) = stop.arm(move || {
            let _ = wake.send(());
        }) else {
            return Ok(String::from("stopped"));
        };

        // Weak: the node listeners kept in `live` hold this.
        let publish = {
            let (live, out) = (Rc::downgrade(live), out.clone());
            Rc::new(move || {
                if let Some(live) = live.upgrade().filter(|l| l.synced.get()) {
                    let state = live.graph.borrow().state();
                    out.say(state);
                }
            })
        };

        // The sync waited for, and whether it is the second one.
        let pending: Rc<Cell<Option<(AsyncSeq, bool)>>> = Rc::default();
        let _core_listener = core
            .add_listener_local()
            .done({
                let (core, live) = (core.downgrade(), live.clone());
                let (pending, publish) = (pending.clone(), publish.clone());
                move |id, seq| {
                    let Some((want, second)) = pending.get() else {
                        return;
                    };
                    if id != pw::core::PW_ID_CORE || want != seq {
                        return;
                    }
                    pending.set(None);
                    // One more round trip brings the info of the nodes bound
                    // during the first.
                    if !second
                        && !live.bound.borrow().is_empty()
                        && let Some(Ok(seq)) = core.upgrade().map(|c| c.sync(0))
                    {
                        pending.set(Some((seq, true)));
                        return;
                    }
                    live.synced.set(true);
                    publish();
                }
            })
            .error({
                let (main_loop, ended) = (main_loop.downgrade(), ended.clone());
                move |id, _seq, _res, message| {
                    if id == pw::core::PW_ID_CORE {
                        *ended.borrow_mut() = format!("PipeWire: {message}");
                        if let Some(l) = main_loop.upgrade() {
                            l.quit();
                        }
                    }
                }
            })
            .register();

        let _registry_listener = registry
            .add_listener_local()
            .global({
                let (registry, live) = (registry.downgrade(), live.clone());
                let publish = publish.clone();
                move |obj| {
                    let Some(props) = obj.props.as_ref() else {
                        return;
                    };
                    match obj.type_ {
                        ObjectType::Node => {
                            let node = NodeInfo::from_props(props.iter());
                            if !node.may_be_video() {
                                return;
                            }
                            let Some(Ok(proxy)) =
                                registry.upgrade().map(|r| r.bind::<pw::node::Node, _>(obj))
                            else {
                                // Better judged by half its properties than
                                // not seen.
                                live.graph.borrow_mut().insert_node(obj.id, node);
                                publish();
                                return;
                            };
                            let listener = follow_node(&proxy, obj.id, node, &live, &publish);
                            live.bound.borrow_mut().insert(obj.id, (listener, proxy));
                        }
                        ObjectType::Link => {
                            if let Some(link) = LinkInfo::from_props(props.iter()) {
                                live.graph.borrow_mut().insert_link(obj.id, link);
                                publish();
                            }
                        }
                        _ => {}
                    }
                }
            })
            .global_remove({
                let (live, publish) = (live.clone(), publish.clone());
                move |id| {
                    live.graph.borrow_mut().remove(id);
                    let gone = live.bound.borrow_mut().remove(&id);
                    drop(gone);
                    publish();
                }
            })
            .register();

        pending.set(Some((core.sync(0)?, false)));
        main_loop.run();

        // While the core they belong to is still there.
        let bound = live.bound.take();
        drop(bound);
        Ok(ended.take())
    }

    /// Keeps the graph's node `id` as its info events describe it.
    fn follow_node(
        proxy: &pw::node::Node,
        id: u32,
        node: NodeInfo,
        live: &Rc<Live>,
        publish: &Rc<impl Fn() + 'static>,
    ) -> pw::node::NodeListener {
        let (live, publish) = (Rc::downgrade(live), publish.clone());
        let node = RefCell::new(node);
        proxy
            .add_listener_local()
            .info(move |info| {
                let Some(live) = live.upgrade() else {
                    return;
                };
                let mut node = node.borrow_mut();
                if let Some(props) = info.props() {
                    node.apply(props.iter());
                }
                node.state = state(info);
                live.graph.borrow_mut().insert_node(id, node.clone());
                drop(node);
                publish();
            })
            .register()
    }

    /// `NodeInfoRef::state` panics on a state it does not know, which would
    /// abort the app from inside a C callback.
    fn state(info: &pw::node::NodeInfoRef) -> NodeState {
        match info.as_raw().state {
            pw::sys::pw_node_state_PW_NODE_STATE_ERROR => NodeState::Error,
            pw::sys::pw_node_state_PW_NODE_STATE_CREATING => NodeState::Creating,
            pw::sys::pw_node_state_PW_NODE_STATE_SUSPENDED => NodeState::Suspended,
            pw::sys::pw_node_state_PW_NODE_STATE_IDLE => NodeState::Idle,
            pw::sys::pw_node_state_PW_NODE_STATE_RUNNING => NodeState::Running,
            _ => NodeState::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ScreencastState::Inactive;
    use super::*;

    fn node(state: NodeState, props: &[(&str, &str)]) -> NodeInfo {
        NodeInfo {
            state,
            ..NodeInfo::from_props(props.iter().copied())
        }
    }

    fn chrome() -> NodeInfo {
        node(
            NodeState::Running,
            &[
                ("media.class", "Stream/Input/Video"),
                ("node.name", "chrome"),
            ],
        )
    }

    /// `source` as node 10, linked to Chrome.
    fn linked(source: NodeInfo) -> Graph {
        let mut g = Graph::default();
        g.insert_node(10, source);
        g.insert_node(20, chrome());
        let link = [("link.output.node", "10"), ("link.input.node", "20")];
        g.insert_link(30, LinkInfo::from_props(link).unwrap());
        g
    }

    fn active(name: &str) -> ScreencastState {
        ScreencastState::Active {
            sources: vec![name.into()],
        }
    }

    /// An Elgato Cam Link 4K, as `pw-dump` shows it.
    fn cam_link(state: NodeState) -> NodeInfo {
        node(
            state,
            &[
                ("media.class", "Video/Source"),
                (
                    "node.name",
                    "v4l2_input.pci-0000_0a_00.0-usb-0_2.1.1.4.4.1_1.0",
                ),
                ("device.api", "v4l2"),
                ("media.role", "Camera"),
                ("device.id", "60"),
            ],
        )
    }

    const XDPH: &[(&str, &str)] = &[
        ("media.class", "Video/Source"),
        ("node.name", "xdg-desktop-portal-hyprland"),
    ];

    #[test]
    fn cameras_are_not_the_screen() {
        let mut idle = Graph::default();
        idle.insert_node(10, cam_link(NodeState::Suspended));
        assert_eq!(idle.state(), Inactive);
        assert_eq!(linked(cam_link(NodeState::Running)).state(), Inactive);
        // Each sign of a camera is enough on its own.
        for sign in [
            ("node.name", "v4l2_input.pci-0"),
            ("node.name", "libcamera_input.__SB_.PCI0"),
            ("device.api", "V4L2"),
            ("device.api", "libcamera"),
            ("media.role", "Camera"),
            ("device.id", "60"),
        ] {
            let cam = node(NodeState::Running, &[("media.class", "Video/Source"), sign]);
            assert_eq!(linked(cam).state(), Inactive, "{sign:?}");
        }
    }

    #[test]
    fn casts_to_a_call_are_the_screen() {
        assert_eq!(
            linked(node(NodeState::Idle, XDPH)).state(),
            active("xdg-desktop-portal-hyprland")
        );
        for (class, name, media) in [
            ("Video/Source", "xdg-desktop-portal-wlr", ""),
            ("Video/Source", "niri", "Mutter.ScreenCast"),
            ("Video/Source/Virtual", "niri", "Mutter.ScreenCast"),
            // What PipeWire calls a stream that sets no class.
            ("Stream/Output/Video", "niri", "niri-screen-cast-src"),
            ("Stream/Output/Video", "gnome-shell", "meta-screen-cast-src"),
            (
                "Stream/Output/Video",
                "kwin_wayland",
                "kwin-screencast-DP-1",
            ),
        ] {
            let props = [
                ("media.class", class),
                ("node.name", name),
                ("media.name", media),
            ];
            let source = node(NodeState::Idle, &props);
            assert_eq!(linked(source).state(), active(name), "{class} {media}");
        }
        // A virtual output on a device is no camera.
        let virt = [
            ("media.class", "Video/Source"),
            ("node.name", "virtual"),
            ("device.id", "7"),
            ("node.virtual", "true"),
        ];
        assert_eq!(
            linked(node(NodeState::Idle, &virt)).state(),
            active("virtual")
        );
    }

    #[test]
    fn a_player_s_output_is_not_the_screen() {
        for (name, media) in [
            ("mpv", "holiday.mkv"),
            ("mpv", "demo-screencast.mkv"),
            ("firefox", "How to record a screencast"),
            ("firefox", "niri vs GNOME: which screen-cast is better"),
        ] {
            let player = [
                ("media.class", "Stream/Output/Video"),
                ("node.name", name),
                ("media.name", media),
            ];
            let player = node(NodeState::Running, &player);
            assert_eq!(linked(player).state(), Inactive, "{name} {media}");
        }
    }

    #[test]
    fn a_stream_s_role_or_compositor_marks_a_cast() {
        const OUT: (&str, &str) = ("media.class", "Stream/Output/Video");
        for (name, props) in [
            ("wayfire", [OUT, ("media.role", "Screen")]),
            (
                "xdg-desktop-portal-cosmic",
                [OUT, ("media.name", "cosmic-screencast")],
            ),
        ] {
            let mut source = node(NodeState::Running, &props);
            source.name = name.into();
            assert_eq!(linked(source).state(), active(name));
        }
        // What takes the screen in has the role too.
        let mut g = Graph::default();
        let mut call = chrome();
        call.role = "Screen".into();
        g.insert_node(20, call);
        assert_eq!(g.state(), Inactive);
    }

    #[test]
    fn a_still_screen_counts_while_its_node_runs() {
        let mut g = Graph::default();
        g.insert_node(10, node(NodeState::Running, XDPH));
        assert_eq!(g.state(), active("xdg-desktop-portal-hyprland"));
        g.insert_node(10, node(NodeState::Suspended, XDPH));
        assert_eq!(g.state(), Inactive);
    }

    #[test]
    fn a_cast_ends_with_its_node_or_its_link() {
        let whole = linked(node(NodeState::Idle, XDPH));
        for id in [10, 20, 30] {
            let mut g = whole.clone();
            assert_ne!(g.state(), Inactive);
            g.remove(id);
            assert_eq!(g.state(), Inactive, "without {id}");
        }
    }

    #[test]
    fn reads_logbook_s_snapshots() {
        for (line, want) in [
            (
                r#"{"event":"snapshot","snapshot":{"meeting":null,"screen":{"path":"a.mp4","phase":"recording"}}}"#,
                Some(true),
            ),
            (
                r#"{"ok":true,"snapshot":{"screen":{"phase":"recording"}}}"#,
                Some(true),
            ),
            (
                r#"{"event":"snapshot","snapshot":{"screen":{"phase":"processing"}}}"#,
                Some(false),
            ),
            (
                r#"{"event":"snapshot","snapshot":{"screen":null,"saving":[{"phase":"processing"}]}}"#,
                Some(false),
            ),
            (
                r#"{"event":"snapshot","snapshot":{"meeting":{"dir":"m"},"screen":null}}"#,
                Some(false),
            ),
            (r#"{"event":"snapshot","snapshot":{}}"#, Some(false)),
            (r#"{"event":"toggle"}"#, None),
            (r#"{"ok":false,"error":"no"}"#, None),
            ("not json", None),
        ] {
            assert_eq!(logbook_recording(line), want, "{line}");
        }
    }

    #[test]
    fn losing_pipewire_is_not_an_idle_screen() {
        let mut u = WatchUpdate::default();
        u.apply(Change::Pipewire(active("xdph")));
        assert!(u.pw_connected && u.is_active());
        u.apply(Change::Pipewire(ScreencastState::Disconnected(
            "gone".into(),
        )));
        assert!(!u.pw_connected && !u.is_active());
        assert_eq!(u.error.as_deref(), Some("gone"));
        u.apply(Change::Pipewire(Inactive));
        assert_eq!(
            u,
            WatchUpdate {
                pw_connected: true,
                ..Default::default()
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn waits_grow_to_five_seconds() {
        let mut b = Backoff::new();
        let waits: Vec<u128> = (0..7).map(|_| b.next().as_millis()).collect();
        assert_eq!(waits, [250, 500, 1000, 2000, 4000, 5000, 5000]);
    }

    /// A bar that shows a capture every second while the snapshot says it
    /// does not record: asked about once, and again when it comes back.
    #[cfg(unix)]
    #[test]
    fn asks_logbook_once_for_each_change_of_the_bar() {
        use std::io::{BufRead, BufReader, Write};
        const OFF: &str = r#"{"class":["off"]}"#;
        const SCREEN: &str = r#"{"class":["recording","screen"]}"#;

        let dir = crate::testing::Scratch::new("logbook-once");
        let path = dir.join("logbook.sock");
        let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let t = std::thread::spawn(move || {
            let accept = || {
                let (s, _) = l.accept().unwrap();
                BufReader::new(&s).read_line(&mut String::new()).unwrap();
                s
            };
            let answer = |screen: &str| {
                writeln!(
                    accept(),
                    r#"{{"ok":true,"snapshot":{{"screen":{screen}}}}}"#
                )
                .unwrap();
            };
            let mut bar = accept();
            answer("null");
            writeln!(bar, "{SCREEN}\n{SCREEN}\n{SCREEN}\n{OFF}\n{SCREEN}").unwrap();
            drop(bar);
            answer(r#"{"phase":"processing"}"#);
            answer(r#"{"phase":"recording"}"#);
            // One question more finds nobody, and ends the session in error.
        });
        let mut heard = vec![];
        logbook_session(&Stop::default(), &path, |a| heard.push(a)).unwrap();
        assert_eq!(heard, [false, false, true]);
        t.join().unwrap();
    }

    /// A Logbook daemon that starts and stops a capture, goes away and
    /// comes back.
    #[cfg(unix)]
    #[test]
    fn follows_logbook_across_restarts_and_stops_when_told() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::{UnixListener, UnixStream};
        const OFF: &str = r#"{"class":["off"]}"#;
        const SCREEN: &str = r#"{"class":["recording","screen"]}"#;

        let dir = crate::testing::Scratch::new("logbook");
        let path = dir.join("logbook.sock");
        let l = UnixListener::bind(&path).unwrap();
        let accept = move |want: &str| -> UnixStream {
            let (s, _) = l.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&s).read_line(&mut line).unwrap();
            assert!(line.contains(want), "{line}");
            s
        };
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(Stop::default());
        let theirs = stop.clone();
        let t = std::thread::spawn(move || {
            follow_logbook(
                &theirs,
                || Some(path.clone()),
                |a| {
                    let _ = tx.send(a);
                },
            );
        });
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let answer = |screen: &str| {
            let mut s = accept("snapshot");
            writeln!(s, r#"{{"ok":true,"snapshot":{{"screen":{screen}}}}}"#).unwrap();
        };

        let mut bar = accept(r#""kind":"bar""#);
        answer("null");
        assert!(!next());
        writeln!(bar, "{OFF}\n{SCREEN}").unwrap();
        answer(r#"{"phase":"recording"}"#);
        assert!(next());
        writeln!(bar, "{SCREEN}\n{OFF}").unwrap();
        answer("null");
        assert!(!next());

        drop(bar);
        assert!(!next());
        let _bar = accept(r#""kind":"bar""#);
        answer(r#"{"phase":"recording"}"#);
        assert!(next());

        // It waits in a read now.
        stop.stop();
        t.join().unwrap();
    }
}
