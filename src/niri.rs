//! Asks niri which monitor the click was on, by talking to its IPC socket
//! (`$NIRI_SOCKET`) directly, without `niri msg`.
//!
//! niri's IPC has no cursor position and gives layer surfaces no geometry.
//! A click focuses the output under the cursor before the bar sees it, so
//! the focused output is the one that was clicked. The bar's edge, size and
//! where along it the icon sits come from the caller's [`BarHint`].

use crate::{Anchor, BarHint, Edge};
use anyhow::{Result, anyhow};
use serde::Deserialize;
#[cfg(unix)]
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

pub fn socket() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("NIRI_SOCKET")?);
    p.exists().then_some(p)
}

#[cfg(not(unix))]
pub fn query(_request: &str) -> Result<String> {
    Err(anyhow!("niri only runs on Linux"))
}

/// Sends one request with no arguments (`FocusedOutput`) and returns the
/// reply line.
#[cfg(unix)]
pub fn query(request: &str) -> Result<String> {
    let path = socket().ok_or_else(|| anyhow!("not running under niri"))?;
    query_at(&path, request)
}

/// Sends one JSON request object to the active niri IPC socket and returns the
/// raw reply line.
#[cfg(not(unix))]
pub fn request(_req: &serde_json::Value) -> Result<String> {
    Err(anyhow!("niri only runs on Linux"))
}

/// Sends one JSON request object to the active niri IPC socket and returns the
/// raw reply line.
#[cfg(unix)]
pub fn request(req: &serde_json::Value) -> Result<String> {
    let path = socket().ok_or_else(|| anyhow!("not running under niri"))?;
    request_at(&path, req)
}

#[cfg(unix)]
pub(crate) fn query_at(path: &std::path::Path, request: &str) -> Result<String> {
    request_at(path, &request.into())
}

#[cfg(unix)]
pub(crate) fn request_at(path: &std::path::Path, request: &serde_json::Value) -> Result<String> {
    let mut s = crate::ipc::Timed::connect(path, crate::ipc::TIMEOUT)?;
    s.write_all(format!("{request}\n").as_bytes())?;
    read_reply(s)
}

#[cfg(unix)]
fn read_reply(s: crate::ipc::Timed) -> Result<String> {
    let mut line = String::new();
    BufReader::new(s.take(crate::ipc::MAX_REPLY)).read_line(&mut line)?;
    Ok(line)
}

/// Subscribes to niri's events. The reply to the request is the first line.
#[cfg(unix)]
pub(crate) fn event_stream_at(path: &std::path::Path) -> Result<std::os::unix::net::UnixStream> {
    let mut s = crate::ipc::Timed::connect(path, crate::ipc::TIMEOUT)?;
    s.write_all(b"\"EventStream\"\n")?;
    Ok(s.into_stream()?)
}

/// Ends the niri session without its confirmation dialog. niri may be gone
/// before it replies.
#[cfg(unix)]
pub(crate) fn exit_at(path: &std::path::Path) -> crate::wm::Result<()> {
    let quit = serde_json::json!({ "Action": { "Quit": { "skip_confirmation": true } } });
    match crate::ipc::last_request(path, format!("{quit}\n").as_bytes(), read_reply) {
        Ok(None) => Ok(()),
        Ok(Some(reply)) if reply.is_empty() => Ok(()),
        Ok(Some(reply)) => parse_action_reply(&reply),
        Err(e) => Err(crate::wm::Error::Ipc(format!("niri exit: {e:#}"))),
    }
}

/// Validates a JSON line returned by a niri `Action` request.
pub fn parse_action_reply(line: &str) -> crate::wm::Result<()> {
    let v: serde_json::Value = serde_json::from_str(line)
        .map_err(|e| crate::wm::Error::Parse(format!("niri reply: {e}")))?;
    if v.get("Ok").is_some() {
        return Ok(());
    }
    if let Some(err) = v.get("Err") {
        let msg = err
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| err.to_string());
        return Err(crate::wm::Error::Ipc(format!("niri: {msg}")));
    }
    Err(crate::wm::Error::Parse(format!(
        "unexpected niri reply: {}",
        line.trim()
    )))
}

/// The Wayland display the niri at `socket` serves, from the socket's name
/// (`niri.wayland-1.1234.sock`).
pub(crate) fn display(socket: &std::path::Path) -> Option<String> {
    let name = socket.file_name()?.to_str()?;
    let (display, _pid) = name
        .strip_prefix("niri.")?
        .strip_suffix(".sock")?
        .rsplit_once('.')?;
    Some(display.to_owned())
}

#[derive(Debug, Clone, Deserialize)]
struct Logical {
    width: f64,
    height: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct Output {
    name: String,
    /// `None` while the output is off.
    logical: Option<Logical>,
}

#[derive(Debug, Deserialize)]
enum Reply {
    Ok(FocusedOutput),
    Err(String),
}

#[derive(Debug, Deserialize)]
enum FocusedOutput {
    FocusedOutput(Option<Output>),
}

/// Works out the anchor from a raw `FocusedOutput` reply. Split out so it
/// can be tested against recorded output.
pub fn compute_anchor(focused_json: &str, hint: BarHint, center: bool) -> Result<Anchor> {
    let out = match serde_json::from_str::<Reply>(focused_json)? {
        Reply::Ok(FocusedOutput::FocusedOutput(o)) => o.ok_or_else(|| anyhow!("no output"))?,
        Reply::Err(e) => return Err(anyhow!("niri: {e}")),
    };
    let size = out.logical.ok_or_else(|| anyhow!("{} is off", out.name))?;
    // Waybar's default position is the top.
    let edge = hint.edge.unwrap_or(Edge::Top);
    let mut reserved = [0.0; 4];
    let side = match edge {
        Edge::Left => 0,
        Edge::Top => 1,
        Edge::Right => 2,
        Edge::Bottom => 3,
    };
    reserved[side] = hint.size.unwrap_or(0.0);
    let (x, y) = crate::along_bar(edge, size.width, size.height, &reserved, hint.along);
    Ok(Anchor {
        monitor: Some(out.name),
        edge,
        x,
        y,
        width: size.width,
        height: size.height,
        reserved,
        center,
        ..Anchor::default()
    })
}

/// Asks niri at `path` for the current anchor.
#[cfg(unix)]
pub fn anchor_at(path: &Path, hint: BarHint, center: bool) -> Option<Anchor> {
    let focused = query_at(path, "FocusedOutput").ok()?;
    compute_anchor(&focused, hint, center).ok()
}

/// Asks niri at `path` for the current anchor.
#[cfg(not(unix))]
pub fn anchor_at(_path: &Path, _hint: BarHint, _center: bool) -> Option<Anchor> {
    None
}

/// Asks niri for the current anchor. `None` outside niri.
pub fn anchor(hint: BarHint, center: bool) -> Option<Anchor> {
    anchor_at(&socket()?, hint, center)
}

#[cfg(test)]
mod tests {
    use super::*;

    // niri 26.04 nested in Hyprland (one `winit` output, flipped).
    const FOCUSED: &str = include_str!("../fixtures/niri-focused-output.json");

    #[test]
    fn focused_output_with_a_hint() {
        let hint = BarHint {
            edge: Some(Edge::Top),
            size: Some(28.0),
            along: Some(1.0),
        };
        let a = compute_anchor(FOCUSED, hint, false).unwrap();
        assert_eq!(a.monitor.as_deref(), Some("winit"));
        assert_eq!(a.edge, Edge::Top);
        assert_eq!((a.width, a.height), (1262.0, 1386.0));
        assert_eq!(a.reserved, [0.0, 28.0, 0.0, 0.0]);
        assert_eq!((a.x, a.y), (1262.0, 14.0));
    }

    #[test]
    fn without_a_hint_the_bar_is_on_top_and_the_icon_in_the_middle() {
        let a = compute_anchor(FOCUSED, BarHint::default(), true).unwrap();
        assert_eq!(a.edge, Edge::Top);
        assert_eq!(a.x, 631.0);
        assert!(a.center);
    }

    #[test]
    fn errors_and_no_output() {
        assert!(
            compute_anchor(
                r#"{"Err":"error parsing request"}"#,
                BarHint::default(),
                false
            )
            .is_err()
        );
        assert!(
            compute_anchor(
                r#"{"Ok":{"FocusedOutput":null}}"#,
                BarHint::default(),
                false
            )
            .is_err()
        );
        let off = r#"{"Ok":{"FocusedOutput":{"name":"DP-1","logical":null}}}"#;
        assert!(compute_anchor(off, BarHint::default(), false).is_err());
    }

    #[test]
    fn the_socket_names_the_display() {
        let of = |s: &str| display(std::path::Path::new(s));
        assert_eq!(
            of("/run/user/1000/niri.wayland-1.4242.sock").as_deref(),
            Some("wayland-1")
        );
        assert_eq!(of("/run/user/1000/other.sock"), None);
    }

    #[cfg(unix)]
    #[test]
    fn asks_for_one_line() {
        use std::os::unix::net::UnixListener;
        let d = crate::testing::Scratch::new("niri");
        let path = d.join("s.sock");
        let l = UnixListener::bind(&path).unwrap();
        let t = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&s).read_line(&mut line).unwrap();
            (&s).write_all(b"{\"Ok\":1}\nmore").unwrap();
            line
        });
        assert_eq!(query_at(&path, "FocusedOutput").unwrap(), "{\"Ok\":1}\n");
        assert_eq!(t.join().unwrap(), "\"FocusedOutput\"\n");
    }
}
