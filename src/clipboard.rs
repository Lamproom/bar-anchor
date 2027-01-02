//! Shared Wayland clipboard helpers (`ext-data-control-v1` with
//! `zwlr-data-control-v1` fallback), bounded pipe I/O, and secret-hint parsing.

/// MIME type offered by password managers alongside sensitive selections.
pub const PASSWORD_HINT_MIME: &str = "x-kde-passwordManagerHint";

/// Standard UTF-8 plain-text MIME types offered for text selections.
pub const TEXT_MIMES: &[&str] = &["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];

/// Returns `true` when an `x-kde-passwordManagerHint` payload should be
/// treated as secret (fails closed on timeout, read error, empty, or unknown).
/// Only an explicit `"public"` value allows recording.
pub fn is_secret_hint(raw: Option<&[u8]>) -> bool {
    let Some(bytes) = raw else {
        return true;
    };
    let mut s = bytes;
    while let Some(&b) = s.first() {
        if b == 0 || b.is_ascii_whitespace() {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&b) = s.last() {
        if b == 0 || b.is_ascii_whitespace() {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    !s.eq_ignore_ascii_case(b"public")
}

#[cfg(all(target_os = "linux", feature = "clipboard"))]
mod linux {
    use super::{PASSWORD_HINT_MIME, TEXT_MIMES};
    pub use crate::wayland::{connect_wayland, roundtrip_timeout};
    use std::io::ErrorKind;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};
    use wayland_client::protocol::{wl_callback, wl_registry, wl_seat};
    use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
    use wayland_protocols::ext::data_control::v1::client::{
        ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
        ext_data_control_manager_v1::ExtDataControlManagerV1,
        ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
        ext_data_control_source_v1::{self, ExtDataControlSourceV1},
    };
    use wayland_protocols_wlr::data_control::v1::client::{
        zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
        zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
        zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
        zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
    };

    const INIT_TIMEOUT: Duration = Duration::from_secs(2);
    const SET_TIMEOUT: Duration = Duration::from_secs(5);
    const SEND_TIMEOUT: Duration = Duration::from_secs(5);
    const MAX_WRITERS: usize = 16;

    /// Non-blocking cloexec Linux `eventfd` used to wake a polling thread.
    pub struct EventFd(OwnedFd);

    impl EventFd {
        /// Creates a new non-blocking close-on-exec `eventfd`.
        pub fn new() -> std::io::Result<Self> {
            // SAFETY: creating an owned non-blocking cloexec eventfd.
            let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: `fd` is a fresh unique fd returned by `eventfd`.
            Ok(Self(unsafe { OwnedFd::from_raw_fd(fd) }))
        }

        /// Wakes any waiter polling this `eventfd`.
        pub fn signal(&self) {
            let one = 1u64;
            // SAFETY: writing 8 bytes to our non-blocking eventfd.
            unsafe {
                let _ = libc::write(
                    self.0.as_raw_fd(),
                    (&one as *const u64).cast::<libc::c_void>(),
                    std::mem::size_of::<u64>(),
                );
            }
        }

        /// Drains all pending counter increments.
        pub fn drain(&self) {
            let mut val = 0u64;
            loop {
                // SAFETY: reading 8 bytes from our non-blocking eventfd.
                let n = unsafe {
                    libc::read(
                        self.0.as_raw_fd(),
                        (&mut val as *mut u64).cast::<libc::c_void>(),
                        std::mem::size_of::<u64>(),
                    )
                };
                if n <= 0 {
                    break;
                }
            }
        }

        /// Returns the underlying raw file descriptor.
        pub fn as_raw_fd(&self) -> RawFd {
            self.0.as_raw_fd()
        }
    }

    /// Sets `O_NONBLOCK` on `fd`, returning `false` if `fcntl` fails.
    pub fn set_nonblock(fd: RawFd) -> bool {
        // SAFETY: `fd` is a valid descriptor supplied by the caller.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if flags < 0 {
                return false;
            }
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == 0
        }
    }

    /// Creates a close-on-exec pipe whose read end is non-blocking.
    pub fn make_pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
        let mut fds = [0 as libc::c_int; 2];
        // SAFETY: `fds` is a valid 2-element output array for `pipe2`.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: both descriptors were freshly created by `pipe2`.
        let rfd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
        let wfd = unsafe { OwnedFd::from_raw_fd(fds[1]) };
        if !set_nonblock(rfd.as_raw_fd()) {
            return Err(std::io::Error::last_os_error());
        }
        Ok((rfd, wfd))
    }

    /// Reads to EOF, giving up after `idle` without a byte or `total`
    /// altogether, or if more than `max_bytes` are received.
    pub fn read_fd_limited(
        fd: OwnedFd,
        max_bytes: usize,
        idle: Duration,
        total: Duration,
    ) -> Option<Vec<u8>> {
        let last = Instant::now() + total;
        let mut deadline = last.min(Instant::now() + idle);
        let raw = fd.as_raw_fd();
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return None;
            }
            let wait_ms = rem.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
            let mut pfd = libc::pollfd {
                fd: raw,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `pfd` points to one valid `pollfd`.
            let rc = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
            if rc < 0 {
                if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                    continue;
                }
                return None;
            }
            if rc == 0 {
                return None;
            }
            if (pfd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0 {
                loop {
                    let take = buf
                        .len()
                        .min(max_bytes.saturating_add(1).saturating_sub(out.len()));
                    if take == 0 {
                        return None;
                    }
                    // SAFETY: `buf[..take]` is valid writable memory.
                    let n = unsafe { libc::read(raw, buf.as_mut_ptr().cast(), take) };
                    if n > 0 {
                        let got = n as usize;
                        if out.len().saturating_add(got) > max_bytes {
                            return None;
                        }
                        out.extend_from_slice(&buf[..got]);
                        deadline = last.min(Instant::now() + idle);
                    } else if n == 0 {
                        return Some(out);
                    } else {
                        let err = std::io::Error::last_os_error();
                        if err.kind() == ErrorKind::Interrupted {
                            continue;
                        }
                        if err.kind() == ErrorKind::WouldBlock {
                            break;
                        }
                        return None;
                    }
                }
                if (pfd.revents & libc::POLLERR) != 0 {
                    return None;
                }
            }
        }
    }

    /// Writes all of `data`, giving up after `idle` in which nothing was read.
    /// A slow reader that keeps making progress still receives the full buffer.
    pub fn write_fd_timeout(fd: OwnedFd, data: &[u8], idle: Duration) {
        let raw = fd.as_raw_fd();
        if !set_nonblock(raw) {
            return;
        }
        let mut deadline = Instant::now() + idle;
        let mut off = 0usize;
        while off < data.len() {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return;
            }
            let wait_ms = rem.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
            let mut pfd = libc::pollfd {
                fd: raw,
                events: libc::POLLOUT,
                revents: 0,
            };
            // SAFETY: `pfd` points to one valid `pollfd`.
            let rc = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
            if rc < 0 {
                if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            if rc == 0 || (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                return;
            }
            if (pfd.revents & libc::POLLOUT) != 0 {
                loop {
                    let rem_slice = &data[off..];
                    // SAFETY: writing from valid immutable slice; EPIPE exits cleanly.
                    let n = unsafe { libc::write(raw, rem_slice.as_ptr().cast(), rem_slice.len()) };
                    if n > 0 {
                        off += n as usize;
                        if off >= data.len() {
                            return;
                        }
                        deadline = Instant::now() + idle;
                    } else if n == 0 {
                        return;
                    } else {
                        let err = std::io::Error::last_os_error();
                        if err.kind() == ErrorKind::Interrupted {
                            continue;
                        }
                        if err.kind() == ErrorKind::WouldBlock {
                            break;
                        }
                        return;
                    }
                }
            }
        }
    }

    struct ProbeState {
        has_ext: bool,
        has_wlr: bool,
        has_seat: bool,
        sync_done: bool,
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for ProbeState {
        fn event(
            state: &mut Self,
            _: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global { interface, .. } = event {
                match interface.as_str() {
                    "ext_data_control_manager_v1" => state.has_ext = true,
                    "zwlr_data_control_manager_v1" => state.has_wlr = true,
                    "wl_seat" => state.has_seat = true,
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<wl_callback::WlCallback, ()> for ProbeState {
        fn event(
            state: &mut Self,
            _: &wl_callback::WlCallback,
            event: wl_callback::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if matches!(event, wl_callback::Event::Done { .. }) {
                state.sync_done = true;
            }
        }
    }

    /// Probes which Wayland data-control protocol the compositor advertises.
    pub fn probe_data_control() -> Result<Option<&'static str>, String> {
        let conn = connect_wayland()?;
        let mut queue = conn.new_event_queue::<ProbeState>();
        let qh = queue.handle();
        let _registry = conn.display().get_registry(&qh, ());
        let mut state = ProbeState {
            has_ext: false,
            has_wlr: false,
            has_seat: false,
            sync_done: false,
        };
        roundtrip_timeout(
            &conn,
            &mut queue,
            &mut state,
            |s| s.sync_done,
            |s| s.sync_done = false,
            INIT_TIMEOUT,
        )?;
        if !state.has_seat {
            return Ok(None);
        }
        if state.has_ext {
            Ok(Some("ext-data-control-v1"))
        } else if state.has_wlr {
            Ok(Some("zwlr-data-control-v1"))
        } else {
            Ok(None)
        }
    }

    /// Selection payload mapping offered MIME types to their bytes.
    #[derive(Debug, Clone)]
    pub struct CopyPayload {
        pub mimes: Vec<(String, Vec<u8>)>,
    }

    impl CopyPayload {
        /// Builds a plain-text UTF-8 selection. When `private` is true, also
        /// advertises [`PASSWORD_HINT_MIME`] with `"secret"` so clipboard
        /// histories skip it.
        pub fn text(bytes: Vec<u8>, private: bool) -> Self {
            let mut mimes: Vec<(String, Vec<u8>)> = TEXT_MIMES
                .iter()
                .map(|m| ((*m).to_string(), bytes.clone()))
                .collect();
            if private {
                mimes.push((PASSWORD_HINT_MIME.to_string(), b"secret".to_vec()));
            }
            Self { mimes }
        }

        /// Builds a selection offering a single MIME type plus an optional
        /// empty ownership marker MIME type.
        pub fn single(mime: impl Into<String>, bytes: Vec<u8>, own_mime: Option<&str>) -> Self {
            let mut mimes = vec![(mime.into(), bytes)];
            if let Some(own) = own_mime.filter(|m| !m.is_empty()) {
                mimes.push((own.to_string(), Vec::new()));
            }
            Self { mimes }
        }

        fn bytes_for(&self, mime: &str) -> &[u8] {
            self.mimes
                .iter()
                .find(|(m, _)| m == mime)
                .map_or(&[], |(_, b)| b.as_slice())
        }
    }

    struct CounterGuard(Arc<AtomicUsize>);

    impl Drop for CounterGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fn try_acquire_slot(counter: &Arc<AtomicUsize>, limit: usize) -> Option<CounterGuard> {
        let mut cur = counter.load(Ordering::Acquire);
        loop {
            if cur >= limit {
                return None;
            }
            match counter.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(CounterGuard(counter.clone())),
                Err(next) => cur = next,
            }
        }
    }

    enum Cmd {
        Set {
            payload: Arc<CopyPayload>,
            reply: mpsc::Sender<Result<(), String>>,
        },
    }

    /// Persistent background Wayland selection owner using
    /// `ext-data-control-v1` with `zwlr-data-control-v1` fallback.
    pub struct ClipboardOwner {
        tx: mpsc::Sender<Cmd>,
        wake: Arc<EventFd>,
        stop: Arc<AtomicBool>,
        others: Arc<AtomicU64>,
    }

    impl Clone for ClipboardOwner {
        fn clone(&self) -> Self {
            Self {
                tx: self.tx.clone(),
                wake: Arc::clone(&self.wake),
                stop: Arc::clone(&self.stop),
                others: Arc::clone(&self.others),
            }
        }
    }

    impl ClipboardOwner {
        /// Starts a clipboard owner thread.
        ///
        /// If `own_mime` is set, incoming selection offers that do not include
        /// that marker increment [`ClipboardOwner::others_count`]. When `lazy`
        /// is false, the thread connects to Wayland immediately.
        pub fn start(own_mime: Option<String>, lazy: bool) -> Result<Self, String> {
            let wake = Arc::new(EventFd::new().map_err(|e| format!("eventfd: {e}"))?);
            let stop = Arc::new(AtomicBool::new(false));
            let others = Arc::new(AtomicU64::new(0));
            let (tx, rx) = mpsc::channel();
            let wake_t = Arc::clone(&wake);
            let stop_t = Arc::clone(&stop);
            let others_t = Arc::clone(&others);
            std::thread::Builder::new()
                .name("ba-clipboard".into())
                .spawn(move || worker(rx, wake_t, stop_t, others_t, own_mime, lazy))
                .map_err(|e| format!("spawn clipboard thread: {e}"))?;
            Ok(Self {
                tx,
                wake,
                stop,
                others,
            })
        }

        /// Number of selections advertised by other apps since startup (when
        /// an `own_mime` marker was provided).
        pub fn others_count(&self) -> u64 {
            self.others.load(Ordering::Acquire)
        }

        /// Replaces the current Wayland selection with `payload`.
        pub fn set(&self, payload: CopyPayload) -> Result<(), String> {
            let (rtx, rrx) = mpsc::channel();
            self.tx
                .send(Cmd::Set {
                    payload: Arc::new(payload),
                    reply: rtx,
                })
                .map_err(|_| "clipboard thread stopped".to_string())?;
            self.wake.signal();
            rrx.recv_timeout(SET_TIMEOUT)
                .map_err(|_| "clipboard owner timed out".to_string())?
        }
    }

    impl Drop for ClipboardOwner {
        fn drop(&mut self) {
            if Arc::strong_count(&self.stop) == 2 {
                self.stop.store(true, Ordering::Release);
                self.wake.signal();
            }
        }
    }

    enum SourceHandle {
        Ext(ExtDataControlSourceV1),
        Wlr(ZwlrDataControlSourceV1),
    }

    enum DeviceHandle {
        Ext {
            mgr: ExtDataControlManagerV1,
            dev: ExtDataControlDeviceV1,
        },
        Wlr {
            mgr: ZwlrDataControlManagerV1,
            dev: ZwlrDataControlDeviceV1,
        },
    }

    struct ClipState {
        seat: Option<wl_seat::WlSeat>,
        ext_mgr: Option<ExtDataControlManagerV1>,
        wlr_mgr: Option<ZwlrDataControlManagerV1>,
        device: Option<DeviceHandle>,
        active_source: Option<SourceHandle>,
        own_mime: Option<String>,
        others: Arc<AtomicU64>,
        writers: Arc<AtomicUsize>,
        offers: std::collections::HashMap<wayland_client::backend::ObjectId, Vec<String>>,
        sync_done: bool,
        finished: bool,
    }

    impl ClipState {
        fn new(own_mime: Option<String>, others: Arc<AtomicU64>) -> Self {
            Self {
                seat: None,
                ext_mgr: None,
                wlr_mgr: None,
                device: None,
                active_source: None,
                own_mime,
                others,
                writers: Arc::new(AtomicUsize::new(0)),
                offers: std::collections::HashMap::new(),
                sync_done: false,
                finished: false,
            }
        }

        fn record_selection(&mut self, id: Option<&wayland_client::backend::ObjectId>) {
            let Some(oid) = id else {
                return;
            };
            let mimes = self.offers.remove(oid).unwrap_or_default();
            if let Some(own) = self.own_mime.as_deref()
                && !mimes.iter().any(|m| m == own)
            {
                self.others.fetch_add(1, Ordering::AcqRel);
            }
        }

        fn set_selection(
            &mut self,
            data: Arc<CopyPayload>,
            qh: &QueueHandle<Self>,
        ) -> Result<(), String> {
            let Some(dev) = &self.device else {
                return Err("no Wayland data-control device".into());
            };
            let new_src = match dev {
                DeviceHandle::Ext { mgr, dev } => {
                    let src = mgr.create_data_source(qh, Arc::clone(&data));
                    for (mime, _) in &data.mimes {
                        src.offer(mime.clone());
                    }
                    dev.set_selection(Some(&src));
                    SourceHandle::Ext(src)
                }
                DeviceHandle::Wlr { mgr, dev } => {
                    let src = mgr.create_data_source(qh, Arc::clone(&data));
                    for (mime, _) in &data.mimes {
                        src.offer(mime.clone());
                    }
                    dev.set_selection(Some(&src));
                    SourceHandle::Wlr(src)
                }
            };
            if let Some(old) = self.active_source.replace(new_src) {
                match old {
                    SourceHandle::Ext(s) => s.destroy(),
                    SourceHandle::Wlr(s) => s.destroy(),
                }
            }
            Ok(())
        }

        fn spawn_writer(&self, fd: OwnedFd, payload: Arc<CopyPayload>, mime_type: String) {
            let Some(slot) = try_acquire_slot(&self.writers, MAX_WRITERS) else {
                return;
            };
            let _ = std::thread::Builder::new()
                .name("ba-clip-send".into())
                .spawn(move || {
                    let _slot = slot;
                    write_fd_timeout(fd, payload.bytes_for(&mime_type), SEND_TIMEOUT);
                });
        }
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for ClipState {
        fn event(
            state: &mut Self,
            registry: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                name,
                interface,
                version,
            } = event
            {
                match interface.as_str() {
                    "wl_seat" if state.seat.is_none() => {
                        state.seat = Some(registry.bind::<wl_seat::WlSeat, _, _>(name, 1, qh, ()));
                    }
                    "ext_data_control_manager_v1" if state.ext_mgr.is_none() => {
                        state.ext_mgr =
                            Some(registry.bind::<ExtDataControlManagerV1, _, _>(name, 1, qh, ()));
                    }
                    "zwlr_data_control_manager_v1" if state.wlr_mgr.is_none() => {
                        let v = version.clamp(1, 2);
                        state.wlr_mgr =
                            Some(registry.bind::<ZwlrDataControlManagerV1, _, _>(name, v, qh, ()));
                    }
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<wl_callback::WlCallback, ()> for ClipState {
        fn event(
            state: &mut Self,
            _: &wl_callback::WlCallback,
            event: wl_callback::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if matches!(event, wl_callback::Event::Done { .. }) {
                state.sync_done = true;
            }
        }
    }

    impl Dispatch<wl_seat::WlSeat, ()> for ClipState {
        fn event(
            _: &mut Self,
            _: &wl_seat::WlSeat,
            _: wl_seat::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ExtDataControlManagerV1, ()> for ClipState {
        fn event(
            _: &mut Self,
            _: &ExtDataControlManagerV1,
            _: wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ExtDataControlDeviceV1, ()> for ClipState {
        fn event(
            state: &mut Self,
            _: &ExtDataControlDeviceV1,
            event: ext_data_control_device_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                ext_data_control_device_v1::Event::Selection { id } => {
                    state.record_selection(id.as_ref().map(Proxy::id).as_ref());
                    if let Some(offer) = id {
                        offer.destroy();
                    }
                }
                ext_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => {
                    state.offers.remove(&offer.id());
                    offer.destroy();
                }
                ext_data_control_device_v1::Event::Finished => {
                    state.finished = true;
                }
                _ => {}
            }
        }

        wayland_client::event_created_child!(ClipState, ExtDataControlDeviceV1, [
            ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
        ]);
    }

    impl Dispatch<ExtDataControlOfferV1, ()> for ClipState {
        fn event(
            state: &mut Self,
            proxy: &ExtDataControlOfferV1,
            event: ext_data_control_offer_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let ext_data_control_offer_v1::Event::Offer { mime_type } = event
                && state.own_mime.is_some()
            {
                state.offers.entry(proxy.id()).or_default().push(mime_type);
            }
        }
    }

    impl Dispatch<ExtDataControlSourceV1, Arc<CopyPayload>> for ClipState {
        fn event(
            state: &mut Self,
            proxy: &ExtDataControlSourceV1,
            event: ext_data_control_source_v1::Event,
            data: &Arc<CopyPayload>,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                ext_data_control_source_v1::Event::Send { fd, mime_type } => {
                    state.spawn_writer(fd, Arc::clone(data), mime_type);
                }
                ext_data_control_source_v1::Event::Cancelled => {
                    if matches!(
                        &state.active_source,
                        Some(SourceHandle::Ext(s)) if s.id() == proxy.id()
                    ) {
                        state.active_source = None;
                    }
                    proxy.destroy();
                }
                _ => {}
            }
        }
    }

    impl Dispatch<ZwlrDataControlManagerV1, ()> for ClipState {
        fn event(
            _: &mut Self,
            _: &ZwlrDataControlManagerV1,
            _: wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ZwlrDataControlDeviceV1, ()> for ClipState {
        fn event(
            state: &mut Self,
            _: &ZwlrDataControlDeviceV1,
            event: zwlr_data_control_device_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_data_control_device_v1::Event::Selection { id } => {
                    state.record_selection(id.as_ref().map(Proxy::id).as_ref());
                    if let Some(offer) = id {
                        offer.destroy();
                    }
                }
                zwlr_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => {
                    state.offers.remove(&offer.id());
                    offer.destroy();
                }
                zwlr_data_control_device_v1::Event::Finished => {
                    state.finished = true;
                }
                _ => {}
            }
        }

        wayland_client::event_created_child!(ClipState, ZwlrDataControlDeviceV1, [
            zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
        ]);
    }

    impl Dispatch<ZwlrDataControlOfferV1, ()> for ClipState {
        fn event(
            state: &mut Self,
            proxy: &ZwlrDataControlOfferV1,
            event: zwlr_data_control_offer_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event
                && state.own_mime.is_some()
            {
                state.offers.entry(proxy.id()).or_default().push(mime_type);
            }
        }
    }

    impl Dispatch<ZwlrDataControlSourceV1, Arc<CopyPayload>> for ClipState {
        fn event(
            state: &mut Self,
            proxy: &ZwlrDataControlSourceV1,
            event: zwlr_data_control_source_v1::Event,
            data: &Arc<CopyPayload>,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_data_control_source_v1::Event::Send { fd, mime_type } => {
                    state.spawn_writer(fd, Arc::clone(data), mime_type);
                }
                zwlr_data_control_source_v1::Event::Cancelled => {
                    if matches!(
                        &state.active_source,
                        Some(SourceHandle::Wlr(s)) if s.id() == proxy.id()
                    ) {
                        state.active_source = None;
                    }
                    proxy.destroy();
                }
                _ => {}
            }
        }
    }

    struct ActiveConn {
        conn: Connection,
        queue: EventQueue<ClipState>,
        state: ClipState,
    }

    fn connect(own_mime: Option<String>, others: Arc<AtomicU64>) -> Result<ActiveConn, String> {
        let conn = connect_wayland()?;
        let mut queue = conn.new_event_queue::<ClipState>();
        let qh = queue.handle();
        let mut state = ClipState::new(own_mime, others);
        let _registry = conn.display().get_registry(&qh, ());
        roundtrip_timeout(
            &conn,
            &mut queue,
            &mut state,
            |s| s.sync_done,
            |s| s.sync_done = false,
            INIT_TIMEOUT,
        )?;
        let seat = state
            .seat
            .clone()
            .ok_or_else(|| "Wayland compositor has no wl_seat".to_string())?;
        let device = if let Some(mgr) = state.ext_mgr.clone() {
            let dev = mgr.get_data_device(&seat, &qh, ());
            DeviceHandle::Ext { mgr, dev }
        } else if let Some(mgr) = state.wlr_mgr.clone() {
            let dev = mgr.get_data_device(&seat, &qh, ());
            DeviceHandle::Wlr { mgr, dev }
        } else {
            return Err(
                "Wayland compositor lacks ext-data-control-v1 and zwlr-data-control-v1".into(),
            );
        };
        state.device = Some(device);
        roundtrip_timeout(
            &conn,
            &mut queue,
            &mut state,
            |s| s.sync_done,
            |s| s.sync_done = false,
            INIT_TIMEOUT,
        )?;
        Ok(ActiveConn { conn, queue, state })
    }

    fn apply_set(
        active: &mut Option<ActiveConn>,
        payload: Arc<CopyPayload>,
        own_mime: &Option<String>,
        others: &Arc<AtomicU64>,
    ) -> Result<(), String> {
        for attempt in 0..2 {
            if active.is_none() {
                *active = Some(connect(own_mime.clone(), Arc::clone(others))?);
            }
            let Some(ac) = active.as_mut() else {
                continue;
            };
            let qh = ac.queue.handle();
            let res = ac
                .state
                .set_selection(Arc::clone(&payload), &qh)
                .and_then(|()| {
                    roundtrip_timeout(
                        &ac.conn,
                        &mut ac.queue,
                        &mut ac.state,
                        |s| s.sync_done,
                        |s| s.sync_done = false,
                        SET_TIMEOUT,
                    )
                });
            match res {
                Ok(()) if !ac.state.finished => return Ok(()),
                Ok(()) => {
                    *active = None;
                    if attempt == 1 {
                        return Err("Wayland data-control device finished".into());
                    }
                }
                Err(e) => {
                    *active = None;
                    if attempt == 1 {
                        return Err(e);
                    }
                }
            }
        }
        Err("clipboard set failed".into())
    }

    fn worker(
        rx: mpsc::Receiver<Cmd>,
        wake: Arc<EventFd>,
        stop: Arc<AtomicBool>,
        others: Arc<AtomicU64>,
        own_mime: Option<String>,
        lazy: bool,
    ) {
        let mut active: Option<ActiveConn> = if lazy {
            None
        } else {
            connect(own_mime.clone(), Arc::clone(&others)).ok()
        };
        while !stop.load(Ordering::Acquire) {
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    Cmd::Set { payload, reply } => {
                        let res = apply_set(&mut active, payload, &own_mime, &others);
                        let _ = reply.send(res);
                    }
                }
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
            if let Some(ac) = active.as_mut() {
                let _ = ac.queue.flush();
                if let Some(guard) = ac.queue.prepare_read() {
                    let wl_fd = guard.connection_fd().as_raw_fd();
                    let mut fds = [
                        libc::pollfd {
                            fd: wake.as_raw_fd(),
                            events: libc::POLLIN,
                            revents: 0,
                        },
                        libc::pollfd {
                            fd: wl_fd,
                            events: libc::POLLIN,
                            revents: 0,
                        },
                    ];
                    // SAFETY: `fds` points to 2 valid `pollfd` entries.
                    let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
                    if n > 0
                        && (fds[1].revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP) != 0)
                    {
                        if guard.read().is_err() {
                            active = None;
                            continue;
                        }
                    } else {
                        drop(guard);
                    }
                    if n > 0 && fds[0].revents != 0 {
                        wake.drain();
                    }
                }
                if let Some(ac) = active.as_mut()
                    && (ac.queue.dispatch_pending(&mut ac.state).is_err() || ac.state.finished)
                {
                    active = None;
                }
            } else {
                let mut pfd = libc::pollfd {
                    fd: wake.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: `pfd` points to one valid `pollfd`.
                let n = unsafe { libc::poll(&mut pfd, 1, -1) };
                if n > 0 {
                    wake.drain();
                } else if n < 0
                    && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
                {
                    return;
                }
            }
        }
    }
}

#[cfg(all(target_os = "linux", feature = "clipboard"))]
pub use linux::{
    ClipboardOwner, CopyPayload, EventFd, connect_wayland, make_pipe, probe_data_control,
    read_fd_limited, roundtrip_timeout, set_nonblock, write_fd_timeout,
};

#[cfg(not(all(target_os = "linux", feature = "clipboard")))]
pub fn probe_data_control() -> Result<Option<&'static str>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_hint_fails_closed() {
        assert!(is_secret_hint(None));
        assert!(is_secret_hint(Some(b"")));
        assert!(is_secret_hint(Some(b" \n\0")));
        assert!(is_secret_hint(Some(b"secret")));
        assert!(is_secret_hint(Some(b"unknown")));
        assert!(!is_secret_hint(Some(b"public")));
        assert!(!is_secret_hint(Some(b"  PUBLIC\n\0")));
    }

    #[cfg(all(target_os = "linux", feature = "clipboard"))]
    mod linux_tests {
        use super::*;
        use std::io::{Read, Write};
        use std::time::Duration;

        const IDLE: Duration = Duration::from_millis(150);

        #[test]
        fn a_slow_reader_gets_everything() {
            let (rfd, wfd) = make_pipe().unwrap();
            let data = vec![7u8; 640 * 1024];
            let len = data.len();
            let writer = std::thread::spawn(move || write_fd_timeout(wfd, &data, IDLE));
            let mut r = std::fs::File::from(rfd);
            let (mut got, mut buf) = (0, vec![0u8; 64 * 1024]);
            loop {
                std::thread::sleep(Duration::from_millis(30));
                match r.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => got += n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => panic!("{e}"),
                }
            }
            writer.join().unwrap();
            assert_eq!(got, len);
        }

        #[test]
        fn a_slow_source_is_read_to_its_end_but_not_for_ever() {
            let slow = |total| {
                let (rfd, wfd) = make_pipe().unwrap();
                let writer = std::thread::spawn(move || {
                    let mut w = std::fs::File::from(wfd);
                    for _ in 0..10 {
                        std::thread::sleep(Duration::from_millis(30));
                        if w.write_all(b"x").is_err() {
                            break;
                        }
                    }
                });
                let got = read_fd_limited(rfd, 1024, IDLE, total);
                writer.join().unwrap();
                got
            };
            assert_eq!(slow(Duration::from_secs(10)).unwrap().len(), 10);
            assert!(slow(Duration::from_millis(200)).is_none());
        }
    }
}
