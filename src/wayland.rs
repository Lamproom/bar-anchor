//! Shared Wayland connection and timeout-bounded roundtrip helpers used by the
//! `clipboard` and `paste` modules on Linux.

use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_callback;
use wayland_client::{Connection, Dispatch, EventQueue};

/// Connects to Wayland using the environment first, falling back to the first
/// `wayland-*` socket in `$XDG_RUNTIME_DIR` without mutating process env.
pub fn connect_wayland() -> Result<Connection, String> {
    if let Ok(conn) = Connection::connect_to_env() {
        return Ok(conn);
    }
    let rt = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| "Wayland unavailable (XDG_RUNTIME_DIR unset)".to_string())?;
    let rt = std::path::PathBuf::from(rt);
    let Ok(rd) = std::fs::read_dir(&rt) else {
        return Err("Wayland unavailable (cannot read XDG_RUNTIME_DIR)".into());
    };
    let mut socks: Vec<std::path::PathBuf> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let s = name.to_string_lossy();
            (s.starts_with("wayland-") && !s.ends_with(".lock")).then_some(e.path())
        })
        .collect();
    socks.sort();
    for sock in socks {
        if let Ok(stream) = UnixStream::connect(&sock)
            && let Ok(conn) = Connection::from_socket(stream)
        {
            return Ok(conn);
        }
    }
    Err("Wayland compositor socket not found".into())
}

/// Performs a Wayland display roundtrip bounded by `timeout`.
pub fn roundtrip_timeout<S>(
    conn: &Connection,
    queue: &mut EventQueue<S>,
    state: &mut S,
    is_done: impl Fn(&S) -> bool,
    reset_done: impl FnOnce(&mut S),
    timeout: Duration,
) -> Result<(), String>
where
    S: Dispatch<wl_callback::WlCallback, ()> + 'static,
{
    reset_done(state);
    let qh = queue.handle();
    let _cb = conn.display().sync(&qh, ());
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(err) = conn.protocol_error() {
            return Err(format!("Wayland protocol error: {err}"));
        }
        if is_done(state) {
            return Ok(());
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err("Wayland roundtrip timed out".into());
        }
        if let Err(e) = conn.flush() {
            match e {
                WaylandError::Io(io) if io.kind() == ErrorKind::WouldBlock => {}
                other => return Err(format!("Wayland flush failed: {other}")),
            }
        }
        queue
            .dispatch_pending(state)
            .map_err(|e| format!("Wayland dispatch failed: {e}"))?;
        if is_done(state) {
            return Ok(());
        }
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let wait_ms = rem.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        let mut pfd = libc::pollfd {
            fd: guard.connection_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` points to one valid `pollfd`.
        let rc = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            drop(guard);
            if err.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("Wayland poll failed: {err}"));
        }
        if rc == 0 {
            drop(guard);
            return Err("Wayland roundtrip timed out".into());
        }
        if let Err(e) = guard.read() {
            match e {
                WaylandError::Io(io) if io.kind() == ErrorKind::WouldBlock => {}
                other => return Err(format!("Wayland read failed: {other}")),
            }
        }
        queue
            .dispatch_pending(state)
            .map_err(|e| format!("Wayland dispatch failed: {e}"))?;
    }
}
