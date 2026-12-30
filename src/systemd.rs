//! Minimal, zero-dependency `sd_notify` helper for Linux systemd user units,
//! and who starts a daemon that has one ([`owns`], [`start`]).
//!
//! Writes datagrams directly to the path or abstract socket named by
//! `NOTIFY_SOCKET`. On non-Linux platforms (or when `NOTIFY_SOCKET` is unset
//! or empty), every function returns `Ok(false)` without error.

#[cfg(target_os = "linux")]
use std::os::linux::net::SocketAddrExt;
#[cfg(target_os = "linux")]
use std::os::unix::net::{SocketAddr, UnixDatagram};
#[cfg(target_os = "linux")]
use std::path::Path;

/// Sends a raw `sd_notify` payload to `NOTIFY_SOCKET`.
///
/// Returns `Ok(true)` if the datagram was sent, or `Ok(false)` if this is not
/// Linux or `NOTIFY_SOCKET` is unset or empty.
pub fn notify(state: &str) -> std::io::Result<bool> {
    #[cfg(target_os = "linux")]
    {
        let Some(sock) = std::env::var_os("NOTIFY_SOCKET") else {
            return Ok(false);
        };
        if sock.is_empty() {
            return Ok(false);
        }
        send_to_socket(&sock, state)?;
        Ok(true)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        Ok(false)
    }
}

/// Signals `READY=1` to systemd.
pub fn notify_ready() -> std::io::Result<bool> {
    notify("READY=1")
}

/// Signals `STOPPING=1` to systemd.
pub fn notify_stopping() -> std::io::Result<bool> {
    notify("STOPPING=1")
}

/// Signals `STATUS=<msg>` to systemd with CR/LF sanitized to spaces.
pub fn notify_status(msg: &str) -> std::io::Result<bool> {
    let clean = sanitize_status(msg);
    notify(&format!("STATUS={clean}"))
}

/// Whether starting the daemon of `unit` is systemd's job: the user unit is
/// enabled, or runs. A client that finds the daemon gone then calls
/// [`start`]; a daemon it started itself would live in the client's control
/// group and die with it (a bar's, when a lamp's module does this after an
/// upgrade), and leave the unit to find its lock taken.
///
/// False where there is no systemd. Not for a dev build: its daemon is
/// never the installed one.
pub fn owns(unit: &str) -> bool {
    quietly(&["is-enabled", unit]) || quietly(&["is-active", unit])
}

/// `systemctl --user start <unit>`, without its output. A unit that waits
/// for its `RestartSec` starts at once. True when systemd says it started;
/// that the daemon answers is the caller's to wait for.
pub fn start(unit: &str) -> bool {
    quietly(&["start", unit])
}

fn quietly(args: &[&str]) -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};
        Command::new("systemctl")
            .args(["--user", "--quiet"])
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = args;
        false
    }
}

fn sanitize_status(msg: &str) -> String {
    msg.replace(['\r', '\n'], " ")
}

#[cfg(target_os = "linux")]
fn send_to_socket(sock: &std::ffi::OsStr, state: &str) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let dg = UnixDatagram::unbound()?;
    let bytes = sock.as_bytes();
    if let Some(name) = bytes.strip_prefix(b"@") {
        let addr = SocketAddr::from_abstract_name(name)?;
        dg.send_to_addr(state.as_bytes(), &addr)?;
    } else {
        dg.send_to(state.as_bytes(), Path::new(sock))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_status_replaces_newlines() {
        assert_eq!(
            sanitize_status("line1\nline2\r\nline3"),
            "line1 line2  line3"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn send_to_pathname_socket_delivers_payloads() {
        use std::time::Duration;
        let dir = crate::testing::Scratch::new("sd-notify");
        let path = dir.join("notify.sock");
        let rx = UnixDatagram::bind(&path).unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();

        let sock = path.as_os_str();
        send_to_socket(sock, "READY=1").unwrap();
        let mut buf = [0u8; 256];
        let n = rx.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"READY=1");

        let status = format!("STATUS={}", sanitize_status("booting\nstage 2\r\nok"));
        send_to_socket(sock, &status).unwrap();
        let n = rx.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"STATUS=booting stage 2  ok");

        send_to_socket(sock, "STOPPING=1").unwrap();
        let n = rx.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"STOPPING=1");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn send_to_abstract_socket_delivers_payload() {
        use std::time::Duration;
        let name = format!("bar-anchor-notify-test-{}", std::process::id());
        let addr = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
        let rx = UnixDatagram::bind_addr(&addr).unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();

        let sock = std::ffi::OsString::from(format!("@{name}"));
        send_to_socket(&sock, "READY=1").unwrap();
        let mut buf = [0u8; 64];
        let n = rx.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"READY=1");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn notify_returns_false_when_socket_unset() {
        if std::env::var_os("NOTIFY_SOCKET").is_none() {
            assert!(!notify_ready().unwrap());
            assert!(!notify_status("x").unwrap());
            assert!(!notify_stopping().unwrap());
        }
    }
}
