//! Roadbed compositor IPC client (`$ROADBED_SOCKET`, Niri-compatible JSON plus
//! Roadbed extension queries for runtime info, layer surfaces, exact window
//! rects, Siding, OLED care, idle inhibitors, profiles, and anchored drawers).

use crate::{Anchor, BarHint, Edge};
use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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
pub(crate) fn display(socket: &Path) -> Option<String> {
    let name = socket.file_name()?.to_str()?;
    let rest = name
        .strip_prefix("roadbed.")
        .or_else(|| name.strip_prefix("niri."))?
        .strip_suffix(".sock")?;
    let (display, _pid) = rest.rsplit_once('.')?;
    Some(display.to_owned())
}

/// Sends one no-argument request to the Roadbed socket at `path` and returns the raw reply line.
#[cfg(unix)]
pub fn query_at(path: &Path, request: &str) -> Result<String> {
    crate::niri::query_at(path, request)
}

/// Sends one JSON request object to the Roadbed socket at `path` and returns the raw reply line.
#[cfg(unix)]
pub fn request_at(path: &Path, req: &serde_json::Value) -> Result<String> {
    crate::niri::request_at(path, req)
}

/// Sends one no-argument request to the active `$ROADBED_SOCKET` and returns the raw reply line.
#[cfg(unix)]
pub fn query(request: &str) -> Result<String> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    query_at(&path, request)
}

/// Sends one no-argument request to the active `$ROADBED_SOCKET` and returns the raw reply line.
#[cfg(not(unix))]
pub fn query(_request: &str) -> Result<String> {
    Err(anyhow!("roadbed only runs on Linux"))
}

/// Sends one JSON request object to the active `$ROADBED_SOCKET` and returns the raw reply line.
#[cfg(unix)]
pub fn request(req: &serde_json::Value) -> Result<String> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    request_at(&path, req)
}

/// Sends one JSON request object to the active `$ROADBED_SOCKET` and returns the raw reply line.
#[cfg(not(unix))]
pub fn request(_req: &serde_json::Value) -> Result<String> {
    Err(anyhow!("roadbed only runs on Linux"))
}

fn parse_ok_field<T: serde::de::DeserializeOwned>(raw: &str, key: &str, label: &str) -> Result<T> {
    let v: serde_json::Value = serde_json::from_str(raw)?;
    if let Some(err) = v.get("Err") {
        let msg = err
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| err.to_string());
        bail!("roadbed {label}: {msg}");
    }
    let field = v
        .get("Ok")
        .and_then(|ok| ok.get(key))
        .ok_or_else(|| anyhow!("unexpected {label} reply: {}", raw.trim()))?;
    Ok(serde_json::from_value(field.clone())?)
}

#[cfg(unix)]
fn parse_ok_handled(raw: &str, label: &str) -> Result<()> {
    let v: serde_json::Value = serde_json::from_str(raw)?;
    if let Some(err) = v.get("Err") {
        let msg = err
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| err.to_string());
        bail!("roadbed {label}: {msg}");
    }
    if v.get("Ok").is_some() {
        return Ok(());
    }
    bail!("unexpected {label} reply: {}", raw.trim())
}

/// Parses a `major.minor.patch` semver triple from a Roadbed version string.
pub fn parse_version_triple(raw: &str) -> Option<(u32, u32, u32)> {
    for tok in raw.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        let mut parts = tok.split('.');
        let (Some(maj), Some(min), Some(pat)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if parts.next().is_some() {
            continue;
        }
        if let (Ok(a), Ok(b), Ok(c)) = (maj.parse(), min.parse(), pat.parse()) {
            return Some((a, b, c));
        }
    }
    None
}

/// Returns the semver triple reported by the installed `roadbed --version` binary.
#[cfg(unix)]
pub fn disk_version_triple() -> Option<(u32, u32, u32)> {
    let out = std::process::Command::new("roadbed")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let stdout = String::from_utf8(out.stdout).ok()?;
    parse_version_triple(&stdout)
}

#[cfg(not(unix))]
pub fn disk_version_triple() -> Option<(u32, u32, u32)> {
    None
}

/// Returns the active Roadbed version triple from live IPC when running under
/// Roadbed, or from `roadbed --version` when no compositor is active and
/// `BAR_ANCHOR_STATE_DIR` is unset.
#[cfg(unix)]
pub fn version_triple() -> Option<(u32, u32, u32)> {
    match crate::Compositor::current() {
        Some(crate::Compositor::Roadbed) => {
            let reply = query("Version").ok()?;
            let v: serde_json::Value = serde_json::from_str(&reply).ok()?;
            let ver = v.get("Ok")?.get("Version")?.as_str()?;
            parse_version_triple(ver)
        }
        Some(_) => None,
        None if std::env::var_os("BAR_ANCHOR_STATE_DIR").is_none() => disk_version_triple(),
        None => None,
    }
}

#[cfg(not(unix))]
pub fn version_triple() -> Option<(u32, u32, u32)> {
    None
}

/// True when the active (or launching) Roadbed supports per-rule `passes` and `offset`.
pub fn supports_per_rule_blur() -> bool {
    version_triple().is_some_and(|v| v >= (0, 2, 2))
}

/// True when the active (or launching) Roadbed supports unified scrim `tint` and fade timings.
pub fn supports_scrim_fade() -> bool {
    version_triple().is_some_and(|v| v >= (0, 2, 3))
}

/// Basic Roadbed runtime info and capability flags from `Request::RoadbedInfo`.
///
/// The `locked`, `honors_activation`, `cursor_x`, and `cursor_y` fields default
/// when talking to Roadbed `v0.1.0`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RoadbedInfo {
    pub version: String,
    pub base_niri: String,
    pub shell_socket: Option<String>,
    pub siding_workspace: String,
    pub active_profile: String,
    pub active_drawer: Option<String>,
    pub trust_active: bool,
    pub blocked_focus_steals: u64,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub honors_activation: bool,
    #[serde(default)]
    pub cursor_x: f64,
    #[serde(default)]
    pub cursor_y: f64,
}

/// Mapped layer-shell surface with global logical geometry from `Request::RoadbedLayers`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RoadbedLayerSurface {
    pub namespace: String,
    pub output: String,
    pub layer: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub pid: Option<i32>,
}

impl RoadbedLayerSurface {
    /// Maps Roadbed's layer name to Hyprland's level string (`"0"` background to `"3"` overlay).
    pub fn layer_level(&self) -> &'static str {
        match self.layer.to_ascii_lowercase().as_str() {
            "background" => "0",
            "bottom" => "1",
            "top" => "2",
            "overlay" => "3",
            _ => "0",
        }
    }

    /// Converts this surface into the `(level, hypr::Layer)` shape used for hit-testing.
    pub fn to_hypr_layer(&self) -> (String, crate::hypr::Layer) {
        (
            self.layer_level().to_owned(),
            crate::hypr::Layer {
                x: self.x,
                y: self.y,
                w: self.width,
                h: self.height,
                namespace: self.namespace.clone(),
                pid: self.pid.map(i64::from),
            },
        )
    }

    fn distance(&self, x: f64, y: f64) -> f64 {
        let dx = (self.x - x).max(x - (self.x + self.width)).max(0.0);
        let dy = (self.y - y).max(y - (self.y + self.height)).max(0.0);
        dx.hypot(dy)
    }
}

/// Active Wayland idle inhibitor from `Request::RoadbedIdleInhibitors`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RoadbedIdleInhibitor {
    pub app_id: String,
    pub title: String,
    pub pid: i32,
    #[serde(default)]
    pub output_name: Option<String>,
}

/// Per-output OLED care telemetry from `Request::RoadbedOledStatus`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RoadbedOledOutput {
    pub output_name: String,
    pub shift_x: i32,
    pub shift_y: i32,
    pub blanked: bool,
    pub static_dwell_secs: u64,
    pub peak_zone_label: String,
}

/// Minted single-use Siding spawn token from `Request::RoadbedSidingSpawn`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RoadbedSidingToken {
    pub value: String,
    pub label: String,
    pub target_hz: u32,
    pub muted: bool,
    pub expires_unix_secs: u64,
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

/// Queries Roadbed runtime info at `path`.
#[cfg(unix)]
pub fn info_at(path: &Path) -> Result<RoadbedInfo> {
    let raw = query_at(path, "RoadbedInfo")?;
    parse_ok_field(&raw, "RoadbedInfo", "RoadbedInfo")
}

/// Queries Roadbed runtime info from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn info() -> Result<RoadbedInfo> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    info_at(&path)
}

/// Queries mapped layer-shell surfaces with logical geometry at `path`.
#[cfg(unix)]
pub fn layers_at(path: &Path) -> Result<Vec<RoadbedLayerSurface>> {
    let raw = query_at(path, "RoadbedLayers")?;
    parse_ok_field(&raw, "RoadbedLayers", "RoadbedLayers")
}

/// Queries mapped layer-shell surfaces from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn layers() -> Result<Vec<RoadbedLayerSurface>> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    layers_at(&path)
}

/// Queries active Wayland idle inhibitors at `path`.
#[cfg(unix)]
pub fn idle_inhibitors_at(path: &Path) -> Result<Vec<RoadbedIdleInhibitor>> {
    let raw = query_at(path, "RoadbedIdleInhibitors")?;
    parse_ok_field(&raw, "RoadbedIdleInhibitors", "RoadbedIdleInhibitors")
}

/// Queries active Wayland idle inhibitors from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn idle_inhibitors() -> Result<Vec<RoadbedIdleInhibitor>> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    idle_inhibitors_at(&path)
}

/// Queries per-output OLED care telemetry at `path`.
#[cfg(unix)]
pub fn oled_status_at(path: &Path) -> Result<Vec<RoadbedOledOutput>> {
    let raw = query_at(path, "RoadbedOledStatus")?;
    parse_ok_field(&raw, "RoadbedOledStatus", "RoadbedOledStatus")
}

/// Queries per-output OLED care telemetry from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn oled_status() -> Result<Vec<RoadbedOledOutput>> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    oled_status_at(&path)
}

/// Blanks or unblanks one output (or all outputs when `output` is `None`) at `path`.
#[cfg(unix)]
pub fn oled_blank_at(path: &Path, output: Option<&str>, blanked: bool) -> Result<()> {
    let req = serde_json::json!({
        "RoadbedOledBlank": {
            "output": output,
            "blanked": blanked,
        }
    });
    let raw = request_at(path, &req)?;
    parse_ok_handled(&raw, "RoadbedOledBlank")
}

/// Blanks or unblanks one output (or all outputs when `output` is `None`) via `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn oled_blank(output: Option<&str>, blanked: bool) -> Result<()> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    oled_blank_at(&path, output, blanked)
}

/// Mints a single-use Siding spawn token at `path`.
#[cfg(unix)]
pub fn siding_spawn_at(
    path: &Path,
    label: &str,
    target_hz: Option<u32>,
    muted: bool,
    ttl_secs: Option<u64>,
) -> Result<RoadbedSidingToken> {
    let req = serde_json::json!({
        "RoadbedSidingSpawn": {
            "label": label,
            "target_hz": target_hz,
            "muted": muted,
            "ttl_secs": ttl_secs,
        }
    });
    let raw = request_at(path, &req)?;
    parse_ok_field(&raw, "RoadbedSidingToken", "RoadbedSidingSpawn")
}

/// Mints a single-use Siding spawn token via `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn siding_spawn(
    label: &str,
    target_hz: Option<u32>,
    muted: bool,
    ttl_secs: Option<u64>,
) -> Result<RoadbedSidingToken> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    siding_spawn_at(&path, label, target_hz, muted, ttl_secs)
}

/// Queries exact tiled and floating window rectangles from Roadbed at `path`.
#[cfg(unix)]
pub fn window_rects_at(path: &Path) -> Result<Vec<RoadbedWindowRect>> {
    let raw = query_at(path, "RoadbedWindowRects")?;
    parse_ok_field(&raw, "RoadbedWindowRects", "RoadbedWindowRects")
}

/// Queries exact window rectangles from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn window_rects() -> Result<Vec<RoadbedWindowRect>> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    window_rects_at(&path)
}

/// Lists offscreen Siding windows from Roadbed at `path`.
#[cfg(unix)]
pub fn siding_list_at(path: &Path) -> Result<Vec<RoadbedSidingWindow>> {
    let raw = query_at(path, "RoadbedSidingList")?;
    parse_ok_field(&raw, "RoadbedSidingWindows", "RoadbedSidingList")
}

/// Lists offscreen Siding windows from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn siding_list() -> Result<Vec<RoadbedSidingWindow>> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    siding_list_at(&path)
}

/// Queries active anchored drawer status from Roadbed at `path`.
#[cfg(unix)]
pub fn drawer_status_at(path: &Path) -> Result<RoadbedDrawerStatus> {
    let raw = query_at(path, "RoadbedDrawerStatus")?;
    parse_ok_field(&raw, "RoadbedDrawerStatus", "RoadbedDrawerStatus")
}

/// Queries active anchored drawer status from the active `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn drawer_status() -> Result<RoadbedDrawerStatus> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    drawer_status_at(&path)
}

/// Switches the active Roadbed session profile at `path`.
#[cfg(unix)]
pub fn set_profile_at(path: &Path, profile: &str) -> Result<String> {
    let req = serde_json::json!({
        "RoadbedProfile": {
            "profile": profile,
        }
    });
    let raw = request_at(path, &req)?;
    parse_ok_field(&raw, "RoadbedProfile", "RoadbedProfile")
}

/// Switches the active Roadbed session profile via `$ROADBED_SOCKET`.
#[cfg(unix)]
pub fn set_profile(profile: &str) -> Result<String> {
    let path = socket().ok_or_else(|| anyhow!("not running under roadbed"))?;
    set_profile_at(&path, profile)
}

#[derive(Debug, Clone, Deserialize)]
struct OutputLogical {
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct OutputEntry {
    name: String,
    logical: Option<OutputLogical>,
}

/// Computes an exact [`Anchor`] from Roadbed cursor coordinates, layer surfaces,
/// and `Outputs` IPC JSON. Falls back to `hint` (or `Edge::Top`) when no bar
/// layer matches `bar_namespace` on the output under the cursor.
pub fn compute_anchor(
    info: &RoadbedInfo,
    layers: &[RoadbedLayerSurface],
    outputs_json: &str,
    bar_namespace: &str,
    hint: BarHint,
    center: bool,
) -> Result<Anchor> {
    let outputs: BTreeMap<String, OutputEntry> =
        parse_ok_field(outputs_json, "Outputs", "Outputs")?;
    let (out, logical) = outputs
        .values()
        .find_map(|o| {
            let l = o.logical.as_ref()?;
            let inside = info.cursor_x >= l.x
                && info.cursor_x < l.x + l.width
                && info.cursor_y >= l.y
                && info.cursor_y < l.y + l.height;
            inside.then_some((o, l))
        })
        .ok_or_else(|| anyhow!("no output contains cursor"))?;
    let (cx, cy) = (info.cursor_x - logical.x, info.cursor_y - logical.y);
    let bar = layers
        .iter()
        .filter(|s| {
            s.output == out.name
                && s.width > 0.0
                && s.height > 0.0
                && crate::handoff::matches_bar_namespace(&s.namespace, bar_namespace)
        })
        .min_by(|a, b| {
            a.distance(info.cursor_x, info.cursor_y)
                .total_cmp(&b.distance(info.cursor_x, info.cursor_y))
        });
    let mut reserved = [0.0; 4];
    let edge = match bar {
        Some(b) => {
            let (bx, by) = (b.x - logical.x, b.y - logical.y);
            let (edge, depth, side) = if b.width >= b.height {
                if by + b.height / 2.0 < logical.height / 2.0 {
                    (Edge::Top, by + b.height, 1)
                } else {
                    (Edge::Bottom, logical.height - by, 3)
                }
            } else if bx + b.width / 2.0 < logical.width / 2.0 {
                (Edge::Left, bx + b.width, 0)
            } else {
                (Edge::Right, logical.width - bx, 2)
            };
            reserved[side] = depth.max(0.0);
            edge
        }
        None => {
            let edge = hint.edge.unwrap_or(Edge::Top);
            let side = match edge {
                Edge::Left => 0,
                Edge::Top => 1,
                Edge::Right => 2,
                Edge::Bottom => 3,
            };
            reserved[side] = hint.size.unwrap_or(0.0);
            edge
        }
    };
    Ok(Anchor {
        monitor: Some(out.name.clone()),
        edge,
        x: cx,
        y: cy,
        width: logical.width,
        height: logical.height,
        reserved,
        center,
        ..Anchor::default()
    })
}

/// Queries Roadbed at `sock` for an exact cursor+layer anchor, falling back to
/// `niri::anchor_at` when `RoadbedInfo`, `RoadbedLayers`, or `Outputs` are
/// unavailable (such as on Roadbed `v0.1.0`) or no output contains the cursor.
#[cfg(unix)]
pub fn anchor_at(sock: &Path, bar_namespace: &str, hint: BarHint, center: bool) -> Option<Anchor> {
    if let Ok(info) = info_at(sock)
        && let Ok(layers) = layers_at(sock)
        && let Ok(outputs) = query_at(sock, "Outputs")
        && let Ok(a) = compute_anchor(&info, &layers, &outputs, bar_namespace, hint, center)
    {
        return Some(a);
    }
    crate::niri::anchor_at(sock, hint, center)
}

/// Queries Roadbed at `sock` for an exact cursor+layer anchor.
#[cfg(not(unix))]
pub fn anchor_at(
    _sock: &Path,
    _bar_namespace: &str,
    _hint: BarHint,
    _center: bool,
) -> Option<Anchor> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTPUTS_DUAL: &str = r#"{"Ok":{"Outputs":{"DP-3":{"name":"DP-3","logical":{"x":0,"y":0,"width":2560,"height":1440,"scale":1.0}},"DP-2":{"name":"DP-2","logical":{"x":2560,"y":0,"width":2560,"height":1440,"scale":1.0}}}}}"#;

    #[cfg(unix)]
    const FOCUSED_DP3: &str =
        r#"{"Ok":{"FocusedOutput":{"name":"DP-3","logical":{"width":2560,"height":1440}}}}"#;

    fn sample_info_v2(cursor_x: f64, cursor_y: f64) -> RoadbedInfo {
        RoadbedInfo {
            version: "0.2.0".into(),
            base_niri: "26.12".into(),
            shell_socket: Some("/run/user/1000/roadbed-shell.sock".into()),
            siding_workspace: "siding".into(),
            active_profile: "desk".into(),
            active_drawer: None,
            trust_active: false,
            blocked_focus_steals: 2,
            locked: true,
            honors_activation: true,
            cursor_x,
            cursor_y,
        }
    }

    fn layer(
        namespace: &str,
        output: &str,
        level: &str,
        rect: [f64; 4],
        pid: Option<i32>,
    ) -> RoadbedLayerSurface {
        RoadbedLayerSurface {
            namespace: namespace.into(),
            output: output.into(),
            layer: level.into(),
            x: rect[0],
            y: rect[1],
            width: rect[2],
            height: rect[3],
            pid,
        }
    }

    #[test]
    fn info_defaults_v2_fields_for_v1_payload() {
        let raw = r#"{"Ok":{"RoadbedInfo":{"version":"0.1.0","base_niri":"26.04","shell_socket":null,"siding_workspace":"siding","active_profile":"desk","active_drawer":null,"trust_active":false,"blocked_focus_steals":0}}}"#;
        let info: RoadbedInfo = parse_ok_field(raw, "RoadbedInfo", "RoadbedInfo").unwrap();
        assert_eq!(info.version, "0.1.0");
        assert!(!info.locked);
        assert!(!info.honors_activation);
        assert_eq!((info.cursor_x, info.cursor_y), (0.0, 0.0));
    }

    #[test]
    fn layer_converts_to_hypr_level_and_rect() {
        for (name, level) in [
            ("background", "0"),
            ("bottom", "1"),
            ("top", "2"),
            ("overlay", "3"),
            ("TOP", "2"),
            ("unknown", "0"),
        ] {
            let s = layer(
                "gantry",
                "DP-2",
                name,
                [2560.0, 1400.0, 2560.0, 40.0],
                Some(77),
            );
            let (lvl, hl) = s.to_hypr_layer();
            assert_eq!(lvl, level);
            assert_eq!(hl.namespace, "gantry");
            assert_eq!(hl.pid, Some(77));
            assert_eq!((hl.x, hl.y, hl.w, hl.h), (2560.0, 1400.0, 2560.0, 40.0));
        }
    }

    #[test]
    fn compute_anchor_uses_cursor_and_matching_bar_layer() {
        let layers = vec![
            layer("gantry", "DP-3", "top", [0.0, 0.0, 2560.0, 32.0], Some(10)),
            layer(
                "gantry",
                "DP-2",
                "top",
                [2560.0, 1400.0, 2560.0, 40.0],
                Some(10),
            ),
            layer("dock", "DP-2", "top", [2560.0, 0.0, 60.0, 1440.0], Some(11)),
        ];
        // "waybar" matches Gantry's surface on the output under the cursor.
        let a = compute_anchor(
            &sample_info_v2(4800.0, 1420.0),
            &layers,
            OUTPUTS_DUAL,
            "waybar",
            BarHint::default(),
            false,
        )
        .unwrap();
        assert_eq!(a.monitor.as_deref(), Some("DP-2"));
        assert_eq!(a.edge, Edge::Bottom);
        assert_eq!((a.x, a.y), (2240.0, 1420.0));
        assert_eq!((a.width, a.height), (2560.0, 1440.0));
        assert_eq!(a.reserved, [0.0, 0.0, 0.0, 40.0]);
        assert!(!a.center);

        // Top bar on DP-3.
        let top = compute_anchor(
            &sample_info_v2(120.0, 16.0),
            &layers,
            OUTPUTS_DUAL,
            "gantry",
            BarHint::default(),
            false,
        )
        .unwrap();
        assert_eq!(top.monitor.as_deref(), Some("DP-3"));
        assert_eq!(top.edge, Edge::Top);
        assert_eq!(top.reserved, [0.0, 32.0, 0.0, 0.0]);

        // Left and right bars.
        let side = vec![
            layer("waybar", "DP-3", "top", [0.0, 0.0, 44.0, 1440.0], Some(1)),
            layer(
                "waybar",
                "DP-2",
                "top",
                [5080.0, 0.0, 40.0, 1440.0],
                Some(1),
            ),
        ];
        let left = compute_anchor(
            &sample_info_v2(20.0, 700.0),
            &side,
            OUTPUTS_DUAL,
            "waybar",
            BarHint::default(),
            false,
        )
        .unwrap();
        assert_eq!(left.edge, Edge::Left);
        assert_eq!(left.reserved, [44.0, 0.0, 0.0, 0.0]);
        let right = compute_anchor(
            &sample_info_v2(5100.0, 700.0),
            &side,
            OUTPUTS_DUAL,
            "waybar",
            BarHint::default(),
            false,
        )
        .unwrap();
        assert_eq!(right.edge, Edge::Right);
        assert_eq!(right.reserved, [0.0, 0.0, 40.0, 0.0]);

        // Multiple bars on the same output pick the closest to the cursor.
        let two = vec![
            layer("waybar", "DP-3", "top", [0.0, 0.0, 2560.0, 28.0], Some(1)),
            layer(
                "waybar",
                "DP-3",
                "top",
                [0.0, 1404.0, 2560.0, 36.0],
                Some(1),
            ),
        ];
        assert_eq!(
            compute_anchor(
                &sample_info_v2(500.0, 1410.0),
                &two,
                OUTPUTS_DUAL,
                "waybar",
                BarHint::default(),
                false,
            )
            .unwrap()
            .edge,
            Edge::Bottom
        );
        assert_eq!(
            compute_anchor(
                &sample_info_v2(500.0, 20.0),
                &two,
                OUTPUTS_DUAL,
                "waybar",
                BarHint::default(),
                false,
            )
            .unwrap()
            .edge,
            Edge::Top
        );

        // No matching bar layer falls back to hint (or Edge::Top) while keeping cursor.
        let hint = BarHint {
            edge: Some(Edge::Bottom),
            size: Some(38.0),
            along: Some(0.9),
        };
        let fallback = compute_anchor(
            &sample_info_v2(3000.0, 1420.0),
            &layers,
            OUTPUTS_DUAL,
            "other-bar",
            hint,
            false,
        )
        .unwrap();
        assert_eq!(fallback.edge, Edge::Bottom);
        assert_eq!(fallback.reserved, [0.0, 0.0, 0.0, 38.0]);
        assert_eq!((fallback.x, fallback.y), (440.0, 1420.0));

        let no_hint = compute_anchor(
            &sample_info_v2(3000.0, 200.0),
            &layers,
            OUTPUTS_DUAL,
            "other-bar",
            BarHint::default(),
            true,
        )
        .unwrap();
        assert_eq!(no_hint.edge, Edge::Top);
        assert_eq!(no_hint.reserved, [0.0; 4]);
        assert!(no_hint.center);

        // Cursor outside all outputs returns Err so anchor_at falls back to FocusedOutput.
        assert!(
            compute_anchor(
                &sample_info_v2(9000.0, 50.0),
                &layers,
                OUTPUTS_DUAL,
                "waybar",
                BarHint::default(),
                false,
            )
            .is_err()
        );
    }

    #[cfg(unix)]
    fn serve_once(
        handler: impl Fn(&str) -> String + Send + 'static,
        count: usize,
    ) -> (
        crate::testing::Scratch,
        PathBuf,
        std::thread::JoinHandle<Vec<String>>,
    ) {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        let dir = crate::testing::Scratch::new("roadbed");
        let path = dir.join("roadbed.wayland-1.123.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::with_capacity(count);
            for _ in 0..count {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let reply = handler(line.trim());
                seen.push(line.trim().to_owned());
                stream.write_all(reply.as_bytes()).unwrap();
                stream.write_all(b"\n").unwrap();
            }
            seen
        });
        (dir, path, handle)
    }

    #[cfg(unix)]
    #[test]
    fn ipc_helpers_round_trip_and_handle_errors() {
        let (_dir, sock, handle) = serve_once(
            |req| {
                match req {
                "\"RoadbedInfo\"" => {
                    r#"{"Ok":{"RoadbedInfo":{"version":"0.2.0","base_niri":"26.12","shell_socket":"/run/user/1000/rb.sock","siding_workspace":"siding","active_profile":"desk","active_drawer":"waybill","trust_active":true,"blocked_focus_steals":3,"locked":true,"honors_activation":false,"cursor_x":2700.0,"cursor_y":1415.0}}}"#.into()
                }
                "\"RoadbedLayers\"" => {
                    r#"{"Ok":{"RoadbedLayers":[{"namespace":"gantry","output":"DP-2","layer":"top","x":2560.0,"y":1400.0,"width":2560.0,"height":40.0,"pid":42}]}}"#.into()
                }
                "\"RoadbedIdleInhibitors\"" => {
                    r#"{"Ok":{"RoadbedIdleInhibitors":[{"app_id":"mpv","title":"clip.mkv","pid":900,"output_name":"DP-2"}]}}"#.into()
                }
                "\"RoadbedOledStatus\"" => {
                    r#"{"Ok":{"RoadbedOledStatus":[{"output_name":"DP-2","shift_x":2,"shift_y":-1,"blanked":false,"static_dwell_secs":120,"peak_zone_label":"bar"}]}}"#.into()
                }
                r if r.contains("\"RoadbedOledBlank\"") && r.contains("\"DP-2\"") => {
                    r#"{"Ok":"Handled"}"#.into()
                }
                r if r.contains("\"RoadbedOledBlank\"") && r.contains("\"output\":null") => {
                    r#"{"Err":"blank denied"}"#.into()
                }
                r if r.contains("\"RoadbedSidingSpawn\"") => {
                    r#"{"Ok":{"RoadbedSidingToken":{"value":"tok-1","label":"build","target_hz":60,"muted":true,"expires_unix_secs":1800000000}}}"#.into()
                }
                "\"RoadbedSidingList\"" => {
                    r#"{"Ok":{"RoadbedSidingWindows":[{"window_id":7,"label":"build","app_id":"kitty","title":"log","real_pid":55,"target_hz":60,"muted":true,"frame_seq":12}]}}"#.into()
                }
                "\"RoadbedDrawerStatus\"" => {
                    r#"{"Ok":{"RoadbedDrawerStatus":{"active_drawer":"waybill","x":10,"y":20,"width":400,"height":300}}}"#.into()
                }
                "\"RoadbedWindowRects\"" => {
                    r#"{"Ok":{"RoadbedWindowRects":[{"window_id":42,"app_id":"kitty","title":"main","output":"DP-2","x":2600.0,"y":40.0,"width":800.0,"height":600.0,"floating":true,"redaction":"none"}]}}"#.into()
                }
                r if r.contains("\"RoadbedProfile\"") => {
                    r#"{"Ok":{"RoadbedProfile":"game"}}"#.into()
                }
                "\"CustomPing\"" => r#"{"Ok":"Handled"}"#.into(),
                _ => r#"{"Err":"unknown request"}"#.into(),
            }
            },
            13,
        );

        let info = info_at(&sock).unwrap();
        assert_eq!(info.version, "0.2.0");
        assert!(info.locked && !info.honors_activation && info.trust_active);
        assert_eq!(info.blocked_focus_steals, 3);
        assert_eq!((info.cursor_x, info.cursor_y), (2700.0, 1415.0));

        let layers = layers_at(&sock).unwrap();
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].pid, Some(42));

        let inh = idle_inhibitors_at(&sock).unwrap();
        assert_eq!(inh[0].app_id, "mpv");
        assert_eq!(inh[0].output_name.as_deref(), Some("DP-2"));

        let oled = oled_status_at(&sock).unwrap();
        assert_eq!(oled[0].output_name, "DP-2");
        assert_eq!((oled[0].shift_x, oled[0].shift_y), (2, -1));

        oled_blank_at(&sock, Some("DP-2"), true).unwrap();
        let blank_err = oled_blank_at(&sock, None, false).unwrap_err();
        assert!(blank_err.to_string().contains("blank denied"));

        let tok = siding_spawn_at(&sock, "build", Some(60), true, Some(300)).unwrap();
        assert_eq!(tok.value, "tok-1");
        assert_eq!(tok.target_hz, 60);

        let siding = siding_list_at(&sock).unwrap();
        assert_eq!(siding[0].window_id, 7);

        let ds = drawer_status_at(&sock).unwrap();
        assert_eq!(ds.active_drawer.as_deref(), Some("waybill"));

        let rects = window_rects_at(&sock).unwrap();
        assert_eq!(rects[0].window_id, 42);
        assert!(rects[0].floating);

        assert_eq!(set_profile_at(&sock, "game").unwrap(), "game");
        assert_eq!(
            query_at(&sock, "CustomPing").unwrap(),
            "{\"Ok\":\"Handled\"}\n"
        );
        let req_reply = request_at(&sock, &serde_json::json!("Missing")).unwrap();
        assert_eq!(req_reply, "{\"Err\":\"unknown request\"}\n");

        let seen = handle.join().unwrap();
        assert_eq!(seen.len(), 13);
        assert!(seen[4].contains("\"output\":\"DP-2\"") && seen[4].contains("\"blanked\":true"));
        assert!(seen[6].contains("\"label\":\"build\"") && seen[6].contains("\"ttl_secs\":300"));
        assert!(seen[10].contains("\"profile\":\"game\""));
    }

    #[cfg(unix)]
    #[test]
    fn anchor_at_uses_v2_and_falls_back_on_v1_or_errors() {
        // v0.2.0: RoadbedInfo + RoadbedLayers + Outputs.
        let (_d2, sock2, h2) = serve_once(
            |req| {
                match req {
                "\"RoadbedInfo\"" => r#"{"Ok":{"RoadbedInfo":{"version":"0.2.0","base_niri":"26.12","shell_socket":null,"siding_workspace":"siding","active_profile":"desk","active_drawer":null,"trust_active":false,"blocked_focus_steals":0,"locked":false,"honors_activation":true,"cursor_x":3200.0,"cursor_y":1425.0}}}"#.into(),
                "\"RoadbedLayers\"" => r#"{"Ok":{"RoadbedLayers":[{"namespace":"gantry","output":"DP-2","layer":"top","x":2560.0,"y":1400.0,"width":2560.0,"height":40.0,"pid":10}]}}"#.into(),
                "\"Outputs\"" => OUTPUTS_DUAL.into(),
                _ => r#"{"Err":"unexpected"}"#.into(),
            }
            },
            3,
        );
        let a = anchor_at(&sock2, "waybar", BarHint::default(), false).unwrap();
        assert_eq!(a.monitor.as_deref(), Some("DP-2"));
        assert_eq!(a.edge, Edge::Bottom);
        assert_eq!((a.x, a.y), (640.0, 1425.0));
        assert_eq!(a.reserved, [0.0, 0.0, 0.0, 40.0]);
        assert_eq!(
            h2.join().unwrap(),
            ["\"RoadbedInfo\"", "\"RoadbedLayers\"", "\"Outputs\""]
        );

        // v0.1.0: RoadbedInfo lacks v2 fields, RoadbedLayers returns Err -> FocusedOutput fallback.
        let (_d1, sock1, h1) = serve_once(
            |req| {
                match req {
                "\"RoadbedInfo\"" => r#"{"Ok":{"RoadbedInfo":{"version":"0.1.0","base_niri":"26.04","shell_socket":null,"siding_workspace":"siding","active_profile":"desk","active_drawer":null,"trust_active":false,"blocked_focus_steals":0}}}"#.into(),
                "\"RoadbedLayers\"" => r#"{"Err":"unknown variant RoadbedLayers"}"#.into(),
                "\"FocusedOutput\"" => FOCUSED_DP3.into(),
                _ => r#"{"Err":"unexpected"}"#.into(),
            }
            },
            3,
        );
        let hint = BarHint {
            edge: Some(Edge::Bottom),
            size: Some(36.0),
            along: Some(0.25),
        };
        let fb1 = anchor_at(&sock1, "waybar", hint, false).unwrap();
        assert_eq!(fb1.monitor.as_deref(), Some("DP-3"));
        assert_eq!(fb1.edge, Edge::Bottom);
        assert_eq!((fb1.x, fb1.y), (640.0, 1422.0));
        h1.join().unwrap();

        // RoadbedInfo Err -> FocusedOutput fallback.
        let (_de, socke, he) = serve_once(
            |req| match req {
                "\"RoadbedInfo\"" => r#"{"Err":"unavailable"}"#.into(),
                "\"FocusedOutput\"" => FOCUSED_DP3.into(),
                _ => r#"{"Err":"unexpected"}"#.into(),
            },
            2,
        );
        let fbe = anchor_at(&socke, "waybar", hint, true).unwrap();
        assert_eq!(fbe.monitor.as_deref(), Some("DP-3"));
        assert!(fbe.center);
        he.join().unwrap();

        // Cursor outside all outputs -> FocusedOutput fallback.
        let (_do, socko, ho) = serve_once(
            |req| {
                match req {
                "\"RoadbedInfo\"" => r#"{"Ok":{"RoadbedInfo":{"version":"0.2.0","base_niri":"26.12","shell_socket":null,"siding_workspace":"siding","active_profile":"desk","active_drawer":null,"trust_active":false,"blocked_focus_steals":0,"locked":false,"honors_activation":false,"cursor_x":9999.0,"cursor_y":9999.0}}}"#.into(),
                "\"RoadbedLayers\"" => r#"{"Ok":{"RoadbedLayers":[]}}"#.into(),
                "\"Outputs\"" => OUTPUTS_DUAL.into(),
                "\"FocusedOutput\"" => FOCUSED_DP3.into(),
                _ => r#"{"Err":"unexpected"}"#.into(),
            }
            },
            4,
        );
        let fbo = anchor_at(&socko, "waybar", hint, false).unwrap();
        assert_eq!(fbo.monitor.as_deref(), Some("DP-3"));
        assert_eq!((fbo.x, fbo.y), (640.0, 1422.0));
        ho.join().unwrap();
    }

    #[test]
    fn parse_version_triple_handles_roadbed_formats() {
        assert_eq!(
            parse_version_triple("roadbed 0.2.3 (abc123, niri 26.12)"),
            Some((0, 2, 3))
        );
        assert_eq!(parse_version_triple("0.2.1"), Some((0, 2, 1)));
        assert_eq!(parse_version_triple("1.2.3.4"), None);
        assert_eq!(parse_version_triple("unknown"), None);
    }
}
