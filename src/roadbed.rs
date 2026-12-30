//! Roadbed compositor IPC client (`$ROADBED_SOCKET`, Niri-compatible JSON plus
//! Roadbed extension queries for exact window rects, Siding, and anchored drawers).

use serde::Deserialize;
use std::path::PathBuf;

/// Returns the active Roadbed IPC socket path from `$ROADBED_SOCKET`, if set and present.
pub fn socket() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("ROADBED_SOCKET")?);
    p.exists().then_some(p)
}

/// Returns the privileged `0600` Roadbed shell Wayland socket path, if set and present.
pub fn roadbed_shell_socket() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("ROADBED_SHELL_SOCKET")?);
    p.exists().then_some(p)
}

/// Extracts the Wayland display name from a Roadbed (or Niri-compatible) socket filename.
pub(crate) fn display(socket: &std::path::Path) -> Option<String> {
    let name = socket.file_name()?.to_str()?;
    let rest = name
        .strip_prefix("roadbed.")
        .or_else(|| name.strip_prefix("niri."))?
        .strip_suffix(".sock")?;
    let (display, _pid) = rest.rsplit_once('.')?;
    Some(display.to_owned())
}

/// Exact screen-space tiled or floating window rectangle from `Request::RoadbedWindowRects`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RoadbedWindowRect {
    pub window_id: u64,
    pub app_id: String,
    pub title: String,
    pub output: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub floating: bool,
    pub redaction: String,
}

/// Tracked Siding window from `Request::RoadbedSidingList`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RoadbedSidingWindow {
    pub window_id: u64,
    pub label: String,
    pub app_id: String,
    pub title: String,
    pub real_pid: i32,
    pub target_hz: u32,
    pub muted: bool,
    pub frame_seq: u64,
}

/// Active anchored drawer status from `Request::RoadbedDrawerStatus`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RoadbedDrawerStatus {
    pub active_drawer: Option<String>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

/// Queries exact tiled and floating window rectangles from Roadbed.
#[cfg(unix)]
pub fn window_rects_at(path: &std::path::Path) -> anyhow::Result<Vec<RoadbedWindowRect>> {
    let raw = crate::niri::query_at(path, "RoadbedWindowRects")?;
    let v: serde_json::Value = serde_json::from_str(&raw)?;
    let arr = v
        .pointer("/Ok/RoadbedWindowRects")
        .ok_or_else(|| anyhow::anyhow!("unexpected RoadbedWindowRects reply: {}", raw.trim()))?;
    Ok(serde_json::from_value(arr.clone())?)
}

/// Queries exact window rectangles from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn window_rects() -> anyhow::Result<Vec<RoadbedWindowRect>> {
    let path = socket().ok_or_else(|| anyhow::anyhow!("not running under roadbed"))?;
    window_rects_at(&path)
}

/// Lists offscreen Siding windows from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn siding_list() -> anyhow::Result<Vec<RoadbedSidingWindow>> {
    let path = socket().ok_or_else(|| anyhow::anyhow!("not running under roadbed"))?;
    let raw = crate::niri::query_at(&path, "RoadbedSidingList")?;
    let v: serde_json::Value = serde_json::from_str(&raw)?;
    let arr = v
        .pointer("/Ok/RoadbedSidingWindows")
        .ok_or_else(|| anyhow::anyhow!("unexpected RoadbedSidingList reply: {}", raw.trim()))?;
    Ok(serde_json::from_value(arr.clone())?)
}

/// Queries active anchored drawer status from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn drawer_status() -> anyhow::Result<RoadbedDrawerStatus> {
    let path = socket().ok_or_else(|| anyhow::anyhow!("not running under roadbed"))?;
    let raw = crate::niri::query_at(&path, "RoadbedDrawerStatus")?;
    let v: serde_json::Value = serde_json::from_str(&raw)?;
    let obj = v
        .pointer("/Ok/RoadbedDrawerStatus")
        .ok_or_else(|| anyhow::anyhow!("unexpected RoadbedDrawerStatus reply: {}", raw.trim()))?;
    Ok(serde_json::from_value(obj.clone())?)
}
