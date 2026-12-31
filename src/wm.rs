//! Typed, compositor-agnostic queries and actions across Hyprland, sway, and niri.
//!
//! Functions return explicit [`Error::Unsupported`] (or [`ScreencastStatus::Unsupported`]
//! / [`ScreencastStatus::EventStreamOnly`] for screencasting) when the active
//! compositor lacks a capability, rather than silently returning empty or false values.

#[cfg(any(unix, test))]
use crate::{hypr, niri, sway};
use serde::{Deserialize, Serialize};
#[cfg(any(unix, test))]
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

/// A Wayland compositor supported by this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Compositor {
    Hyprland,
    Sway,
    Niri,
    Roadbed,
}

impl Compositor {
    pub fn as_str(self) -> &'static str {
        match self {
            Compositor::Hyprland => crate::HYPRLAND,
            Compositor::Sway => crate::SWAY,
            Compositor::Niri => crate::NIRI,
            Compositor::Roadbed => crate::ROADBED,
        }
    }

    /// True for Niri and Niri-compatible forks (Roadbed).
    pub fn is_niri_like(self) -> bool {
        matches!(self, Compositor::Niri | Compositor::Roadbed)
    }

    /// The compositor whose IPC answers in this environment.
    pub fn current() -> Option<Compositor> {
        compositor_kind()
    }
}

impl fmt::Display for Compositor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed errors returned by compositor-agnostic queries and actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NoCompositor,
    Unsupported {
        compositor: Compositor,
        capability: &'static str,
        detail: &'static str,
    },
    NotFound(String),
    Ipc(String),
    Parse(String),
}

impl Error {
    pub fn is_unsupported(&self) -> bool {
        matches!(self, Error::Unsupported { .. })
    }

    pub fn is_no_compositor(&self) -> bool {
        matches!(self, Error::NoCompositor)
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, Error::NotFound(_))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoCompositor => f.write_str("no supported compositor IPC found"),
            Error::Unsupported {
                compositor,
                capability,
                detail,
            } => write!(f, "{compositor} does not support {capability}: {detail}"),
            Error::NotFound(msg) => write!(f, "not found: {msg}"),
            Error::Ipc(msg) => write!(f, "compositor IPC error: {msg}"),
            Error::Parse(msg) => write!(f, "compositor reply parse error: {msg}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Reference to a workspace attached to a monitor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceTag {
    pub id: i64,
    pub name: String,
}

/// Logical monitor description normalized across Hyprland, sway, and niri.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Monitor {
    pub id: Option<i64>,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub reserved: [f64; 4],
    pub focused: bool,
    pub active_workspace: Option<WorkspaceTag>,
    pub special_workspace: Option<WorkspaceTag>,
}

/// One advertised physical display mode (resolution + refresh rate in millihertz).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputMode {
    pub width: u32,
    pub height: u32,
    pub refresh_mhz: u32,
    pub preferred: bool,
    pub current: bool,
}

impl OutputMode {
    /// Formats this mode as `WxH@Hz.mmm` for KDL/config output.
    pub fn format_kdl(&self) -> String {
        let hz = self.refresh_mhz / 1000;
        let mhz = self.refresh_mhz % 1000;
        format!("{}x{}@{hz}.{mhz:03}", self.width, self.height)
    }

    /// Parses `WxH@Hz` or `WxH` into `(width, height, refresh_mhz)`.
    pub fn parse_spec(spec: &str) -> Option<(u32, u32, Option<u32>)> {
        let trimmed = spec.trim().trim_end_matches("Hz").trim_end_matches("hz");
        let (res, rate_s) = match trimmed.split_once('@') {
            Some((r, hz)) => (r.trim(), Some(hz.trim())),
            None => (trimmed, None),
        };
        let (ws, hs) = res.split_once('x').or_else(|| res.split_once('X'))?;
        let width: u32 = ws.trim().parse().ok().filter(|&v| v > 0)?;
        let height: u32 = hs.trim().parse().ok().filter(|&v| v > 0)?;
        let refresh_mhz = match rate_s {
            Some(rs) => {
                let hz: f64 = rs
                    .parse()
                    .ok()
                    .filter(|v: &f64| v.is_finite() && *v > 0.0)?;
                Some((hz * 1000.0).round() as u32)
            }
            None => None,
        };
        Some((width, height, refresh_mhz))
    }
}

/// Output rotation and reflection normalized across compositors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum OutputTransform {
    #[default]
    Normal,
    #[serde(rename = "90")]
    Rotate90,
    #[serde(rename = "180")]
    Rotate180,
    #[serde(rename = "270")]
    Rotate270,
    Flipped,
    #[serde(rename = "flipped-90")]
    Flipped90,
    #[serde(rename = "flipped-180")]
    Flipped180,
    #[serde(rename = "flipped-270")]
    Flipped270,
}

impl OutputTransform {
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::Rotate90,
        Self::Rotate180,
        Self::Rotate270,
        Self::Flipped,
        Self::Flipped90,
        Self::Flipped180,
        Self::Flipped270,
    ];

    /// KDL transform token used by niri config files.
    pub fn kdl_name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Rotate90 => "90",
            Self::Rotate180 => "180",
            Self::Rotate270 => "270",
            Self::Flipped => "flipped",
            Self::Flipped90 => "flipped-90",
            Self::Flipped180 => "flipped-180",
            Self::Flipped270 => "flipped-270",
        }
    }

    /// JSON variant string expected by niri `OutputAction::Transform`.
    pub fn niri_ipc_name(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Rotate90 => "90",
            Self::Rotate180 => "180",
            Self::Rotate270 => "270",
            Self::Flipped => "Flipped",
            Self::Flipped90 => "Flipped90",
            Self::Flipped180 => "Flipped180",
            Self::Flipped270 => "Flipped270",
        }
    }

    /// Transform token expected by sway IPC and config.
    pub fn sway_name(self) -> &'static str {
        self.kdl_name()
    }

    /// Returns true when width and height swap in logical space.
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::Rotate90 | Self::Rotate270 | Self::Flipped90 | Self::Flipped270
        )
    }

    /// Parses transform names emitted by niri, sway, or Hyprland.
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "normal" | "0" => Self::Normal,
            "90" | "_90" | "1" => Self::Rotate90,
            "180" | "_180" | "2" => Self::Rotate180,
            "270" | "_270" | "3" => Self::Rotate270,
            "flipped" | "4" => Self::Flipped,
            "flipped-90" | "flipped90" | "5" => Self::Flipped90,
            "flipped-180" | "flipped180" | "6" => Self::Flipped180,
            "flipped-270" | "flipped270" | "7" => Self::Flipped270,
            _ => Self::Normal,
        }
    }
}

/// Hardware-level output descriptor normalized across niri, sway, and Hyprland.
/// Includes disabled outputs when the compositor reports them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputInfo {
    pub name: String,
    pub make: String,
    pub model: String,
    pub serial: Option<String>,
    pub physical_mm: Option<[u32; 2]>,
    pub enabled: bool,
    pub focused: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub transform: OutputTransform,
    pub vrr_supported: bool,
    pub vrr_enabled: bool,
    pub modes: Vec<OutputMode>,
}

/// Workspace description normalized across Hyprland, sway, and niri.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: i64,
    pub name: String,
    pub monitor: String,
    pub windows: usize,
    pub active: bool,
    pub focused: bool,
    pub urgent: bool,
    pub has_fullscreen: bool,
    pub last_window_title: String,
    pub tiled_layout: String,
    /// Compositor-internal unique workspace id when distinct from `id` (niri).
    pub opaque_id: Option<u64>,
}

/// Window description normalized across Hyprland, sway, and niri.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub id: String,
    pub app_id: String,
    pub initial_app_id: String,
    pub title: String,
    pub pid: Option<i64>,
    pub workspace_id: i64,
    pub workspace_name: String,
    pub monitor: Option<String>,
    pub monitor_id: Option<i64>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub has_geometry: bool,
    pub mapped: bool,
    pub hidden: bool,
    pub visible: bool,
    pub focused: bool,
    pub floating: bool,
    pub pinned: bool,
    pub fullscreen: bool,
    pub urgent: bool,
    pub focus_history_id: Option<i64>,
}

/// Identifies a target window for focus, close, or move operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowTarget {
    Id(String),
    AppId(String),
    Pid(i64),
}

/// Identifies a workspace for switch or move operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceRef {
    Id(i64),
    Name(String),
}

impl WorkspaceRef {
    /// Parses a numeric workspace id or falls back to a workspace name.
    pub fn parse(s: &str) -> WorkspaceRef {
        let trimmed = s.trim();
        match trimmed.parse::<i64>() {
            Ok(id) => WorkspaceRef::Id(id),
            Err(_) => WorkspaceRef::Name(trimmed.to_owned()),
        }
    }
}

/// Keybind metadata returned by [`binds`] (Hyprland and niri).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Bind {
    pub modmask: u32,
    pub key: String,
    pub keycode: u32,
    pub description: String,
    pub has_description: bool,
    pub mouse: bool,
    pub release: bool,
    pub repeat: bool,
    pub locked: bool,
    pub submap: String,
    pub dispatcher: String,
    pub arg: String,
    pub lua_dispatch: Option<String>,
    /// A command that does what the bind does, when the compositor's config
    /// says it (niri).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argv: Option<Vec<String>>,
}

/// Point-in-time screen-share status reported by [`screencasting`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreencastStatus {
    Active {
        count: usize,
    },
    Inactive,
    /// Hyprland emits screencast events on `.socket2.sock` and cannot answer
    /// point-in-time queries.
    EventStreamOnly {
        compositor: Compositor,
    },
    /// The compositor or running version cannot report screen shares.
    Unsupported {
        compositor: Compositor,
        reason: String,
    },
}

/// One start or stop event parsed from Hyprland's `.socket2.sock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreencastEvent {
    Started { kind: String },
    Stopped { kind: String },
}

/// The active compositor kind, if one answers here.
pub fn compositor_kind() -> Option<Compositor> {
    match crate::compositor()? {
        crate::HYPRLAND => Some(Compositor::Hyprland),
        crate::SWAY => Some(Compositor::Sway),
        crate::NIRI => Some(Compositor::Niri),
        crate::ROADBED => Some(Compositor::Roadbed),
        _ => None,
    }
}

/// Returns the active Niri-compatible IPC socket path (`$ROADBED_SOCKET` or
/// `$NIRI_SOCKET`), if the running compositor is Roadbed or Niri.
pub fn niri_like_socket() -> Option<PathBuf> {
    #[cfg(unix)]
    {
        match active().ok()? {
            (Compositor::Roadbed | Compositor::Niri, sock) => Some(sock),
            _ => None,
        }
    }
    #[cfg(not(unix))]
    {
        None
    }
}

#[cfg(unix)]
fn active() -> Result<(Compositor, PathBuf)> {
    let c = crate::active_candidate().ok_or(Error::NoCompositor)?;
    let kind = match c.name {
        crate::HYPRLAND => Compositor::Hyprland,
        crate::SWAY => Compositor::Sway,
        crate::NIRI => Compositor::Niri,
        crate::ROADBED => Compositor::Roadbed,
        _ => return Err(Error::NoCompositor),
    };
    Ok((kind, c.socket))
}

#[cfg(unix)]
fn hypr_q(sock: &Path, cmd: &str) -> Result<String> {
    hypr::query_at(sock, cmd).map_err(|e| Error::Ipc(format!("Hyprland {cmd}: {e:#}")))
}

#[cfg(unix)]
fn sway_q(sock: &Path, kind: u32) -> Result<String> {
    sway::query_at(sock, kind).map_err(|e| Error::Ipc(format!("sway query {kind}: {e:#}")))
}

#[cfg(unix)]
fn sway_cmd(sock: &Path, cmd: &str) -> Result<()> {
    let reply = sway::send_at(sock, sway::RUN_COMMAND, cmd.as_bytes())
        .map_err(|e| Error::Ipc(format!("sway command: {e:#}")))?;
    sway::parse_command_reply(&reply)
}

#[cfg(unix)]
fn niri_q(sock: &Path, req: &str) -> Result<String> {
    niri::query_at(sock, req).map_err(|e| Error::Ipc(format!("niri {req}: {e:#}")))
}

#[cfg(unix)]
fn niri_act(sock: &Path, req: &serde_json::Value) -> Result<()> {
    let reply =
        niri::request_at(sock, req).map_err(|e| Error::Ipc(format!("niri action: {e:#}")))?;
    niri::parse_action_reply(&reply)
}

/// Lists connected hardware outputs (including disabled ones) on the active compositor.
pub fn outputs() -> Result<Vec<OutputInfo>> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        match kind {
            Compositor::Hyprland => {
                let raw =
                    hypr_q(&sock, "j/monitors all").or_else(|_| hypr_q(&sock, "j/monitors"))?;
                parse_hypr_output_infos(&raw)
            }
            Compositor::Sway => parse_sway_output_infos(&sway_q(&sock, sway::GET_OUTPUTS)?),
            Compositor::Niri | Compositor::Roadbed => {
                let outs = niri_q(&sock, "Outputs")?;
                let ws = niri_q(&sock, "Workspaces").unwrap_or_default();
                parse_niri_output_infos(&outs, &ws)
            }
        }
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

/// Lists enabled logical monitors on the active compositor.
pub fn monitors() -> Result<Vec<Monitor>> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        match kind {
            Compositor::Hyprland => parse_hypr_monitors(&hypr_q(&sock, "j/monitors")?),
            Compositor::Sway => {
                let outs = sway_q(&sock, sway::GET_OUTPUTS)?;
                let ws = sway_q(&sock, sway::GET_WORKSPACES).unwrap_or_default();
                parse_sway_monitors(&outs, &ws)
            }
            Compositor::Niri | Compositor::Roadbed => {
                let outs = niri_q(&sock, "Outputs")?;
                let ws = niri_q(&sock, "Workspaces").unwrap_or_default();
                parse_niri_monitors(&outs, &ws)
            }
        }
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

/// Lists workspaces sorted by id on the active compositor.
pub fn workspaces() -> Result<Vec<Workspace>> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        match kind {
            Compositor::Hyprland => {
                let ws = hypr_q(&sock, "j/workspaces")?;
                let mons = hypr_q(&sock, "j/monitors").unwrap_or_default();
                parse_hypr_workspaces(&ws, &mons)
            }
            Compositor::Sway => {
                let ws = sway_q(&sock, sway::GET_WORKSPACES)?;
                let tree = sway_q(&sock, sway::GET_TREE).unwrap_or_default();
                parse_sway_workspaces(&ws, &tree)
            }
            Compositor::Niri | Compositor::Roadbed => {
                let ws = niri_q(&sock, "Workspaces")?;
                let wins = niri_q(&sock, "Windows").unwrap_or_default();
                parse_niri_workspaces(&ws, &wins)
            }
        }
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

/// Returns the currently focused workspace, if any.
pub fn active_workspace() -> Result<Option<Workspace>> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        match kind {
            Compositor::Hyprland => {
                parse_hypr_active_workspace(&hypr_q(&sock, "j/activeworkspace")?)
            }
            Compositor::Sway => parse_sway_active_workspace(&sway_q(&sock, sway::GET_WORKSPACES)?),
            Compositor::Niri | Compositor::Roadbed => {
                parse_niri_active_workspace(&niri_q(&sock, "Workspaces")?)
            }
        }
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

/// Lists windows on the active compositor.
pub fn windows() -> Result<Vec<Window>> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        windows_at(&sock, kind)
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

/// Returns the currently focused window, if any.
pub fn active_window() -> Result<Option<Window>> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        match kind {
            Compositor::Hyprland => parse_hypr_active_window(&hypr_q(&sock, "j/activewindow")?),
            Compositor::Sway => parse_sway_active_window(&sway_q(&sock, sway::GET_TREE)?),
            Compositor::Niri | Compositor::Roadbed => {
                let fw = niri_q(&sock, "FocusedWindow")?;
                let ws = if niri_focused_has_workspace(&fw) {
                    niri_q(&sock, "Workspaces").unwrap_or_default()
                } else {
                    String::new()
                };
                parse_niri_active_window(&fw, &ws)
            }
        }
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

/// Focuses the window identified by `target`.
pub fn focus(target: &WindowTarget) -> Result<()> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        let id = resolve_target(target, &sock, kind)?;
        match kind {
            Compositor::Hyprland => {
                let addr = check_hypr_addr(&id)?;
                hypr::dispatch_with_fallback_at(
                    &sock,
                    &format!("hl.dsp.focus({{ window = \"address:{addr}\" }})"),
                    &format!("focuswindow address:{addr}"),
                )
            }
            Compositor::Sway => {
                let cid = parse_numeric_id(&id, "sway container id")?;
                sway_cmd(&sock, &format!("[con_id={cid}] focus"))
            }
            Compositor::Niri | Compositor::Roadbed => {
                let wid = parse_numeric_id(&id, "niri window id")?;
                niri_act(
                    &sock,
                    &serde_json::json!({ "Action": { "FocusWindow": { "id": wid } } }),
                )
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = target;
        Err(Error::NoCompositor)
    }
}

/// Closes the window identified by `target`.
pub fn close(target: &WindowTarget) -> Result<()> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        let id = resolve_target(target, &sock, kind)?;
        match kind {
            Compositor::Hyprland => {
                let addr = check_hypr_addr(&id)?;
                hypr::dispatch_with_fallback_at(
                    &sock,
                    &format!("hl.dsp.window.close({{ window = \"address:{addr}\" }})"),
                    &format!("closewindow address:{addr}"),
                )
            }
            Compositor::Sway => {
                let cid = parse_numeric_id(&id, "sway container id")?;
                sway_cmd(&sock, &format!("[con_id={cid}] kill"))
            }
            Compositor::Niri | Compositor::Roadbed => {
                let wid = parse_numeric_id(&id, "niri window id")?;
                niri_act(
                    &sock,
                    &serde_json::json!({ "Action": { "CloseWindow": { "id": wid } } }),
                )
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = target;
        Err(Error::NoCompositor)
    }
}

/// Moves the window identified by `target` to `workspace`, optionally focusing it.
pub fn move_window(target: &WindowTarget, workspace: &WorkspaceRef, follow: bool) -> Result<()> {
    #[cfg(unix)]
    {
        validate_workspace_ref(workspace)?;
        let (kind, sock) = active()?;
        let id = resolve_target(target, &sock, kind)?;
        match kind {
            Compositor::Hyprland => {
                let addr = check_hypr_addr(&id)?;
                let (lua_ws, legacy_ws) = hypr_workspace_args(workspace);
                let legacy_cmd = if follow {
                    format!("movetoworkspace {legacy_ws},address:{addr}")
                } else {
                    format!("movetoworkspacesilent {legacy_ws},address:{addr}")
                };
                hypr::dispatch_with_fallback_at(
                    &sock,
                    &format!(
                        "hl.dsp.window.move({{ window = \"address:{addr}\", workspace = {lua_ws}, follow = {follow} }})"
                    ),
                    &legacy_cmd,
                )
            }
            Compositor::Sway => {
                let cid = parse_numeric_id(&id, "sway container id")?;
                let ws_arg = sway_workspace_arg(workspace);
                let cmd = if follow {
                    format!(
                        "[con_id={cid}] move container to workspace {ws_arg}; [con_id={cid}] focus"
                    )
                } else {
                    format!("[con_id={cid}] move container to workspace {ws_arg}")
                };
                sway_cmd(&sock, &cmd)
            }
            Compositor::Niri | Compositor::Roadbed => {
                let wid = parse_numeric_id(&id, "niri window id")?;
                let reference = niri_resolve_workspace_ref(&sock, workspace)?;
                niri_act(
                    &sock,
                    &serde_json::json!({
                        "Action": {
                            "MoveWindowToWorkspace": {
                                "window_id": wid,
                                "reference": reference,
                                "focus": follow
                            }
                        }
                    }),
                )
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (target, workspace, follow);
        Err(Error::NoCompositor)
    }
}

/// Switches focus to `workspace`.
pub fn switch_workspace(workspace: &WorkspaceRef) -> Result<()> {
    #[cfg(unix)]
    {
        validate_workspace_ref(workspace)?;
        let (kind, sock) = active()?;
        match kind {
            Compositor::Hyprland => {
                let (lua_ws, legacy_ws) = hypr_workspace_args(workspace);
                hypr::dispatch_with_fallback_at(
                    &sock,
                    &format!("hl.dsp.focus({{ workspace = {lua_ws} }})"),
                    &format!("workspace {legacy_ws}"),
                )
            }
            Compositor::Sway => {
                let ws_arg = sway_workspace_arg(workspace);
                sway_cmd(&sock, &format!("workspace {ws_arg}"))
            }
            Compositor::Niri | Compositor::Roadbed => {
                let reference = niri_resolve_workspace_ref(&sock, workspace)?;
                niri_act(
                    &sock,
                    &serde_json::json!({
                        "Action": { "FocusWorkspace": { "reference": reference } }
                    }),
                )
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = workspace;
        Err(Error::NoCompositor)
    }
}

/// Ends the compositor's session, without asking. Everything in it closes.
pub fn exit_session() -> Result<()> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        exit_session_at(kind, &sock)
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

#[cfg(unix)]
fn exit_session_at(kind: Compositor, sock: &Path) -> Result<()> {
    match kind {
        Compositor::Hyprland => hypr::exit_at(sock),
        Compositor::Sway => sway::exit_at(sock),
        Compositor::Niri | Compositor::Roadbed => niri::exit_at(sock),
    }
}

/// Lists compositor keybinds: Hyprland's with their Lua dispatcher expressions
/// when available, niri's from its `config.kdl` with the command each stands for.
pub fn binds() -> Result<Vec<Bind>> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        match kind {
            Compositor::Hyprland => {
                let raw = hypr_q(&sock, "j/binds")?;
                let lua = hypr::config_dir()
                    .map(|d| hypr::read_lua_binds(&d))
                    .unwrap_or_default();
                parse_hypr_binds(&raw, &lua)
            }
            Compositor::Sway => Err(Error::Unsupported {
                compositor: Compositor::Sway,
                capability: "keybind listing",
                detail: "sway IPC does not expose structured keybinds",
            }),
            Compositor::Niri | Compositor::Roadbed => {
                let path = crate::niri_binds::config_file_for(kind)
                    .ok_or_else(|| Error::NotFound("niri/roadbed config.kdl".into()))?;
                crate::niri_binds::read(&path)
                    .map_err(|e| Error::Parse(format!("{}: {e}", path.display())))
            }
        }
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

/// Dispatches a Hyprland Lua bind expression.
pub fn dispatch_bind(expr: &str) -> Result<()> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        match kind {
            Compositor::Hyprland => hypr::dispatch_at(&sock, expr),
            Compositor::Sway | Compositor::Niri | Compositor::Roadbed => Err(Error::Unsupported {
                compositor: kind,
                capability: "Hyprland Lua dispatch",
                detail: "only Hyprland accepts Lua dispatcher expressions",
            }),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = expr;
        Err(Error::NoCompositor)
    }
}

/// Reports whether the active compositor can tell if the screen is shared.
pub fn screencasting() -> Result<ScreencastStatus> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        match kind {
            Compositor::Hyprland => Ok(ScreencastStatus::EventStreamOnly {
                compositor: Compositor::Hyprland,
            }),
            Compositor::Sway => Ok(ScreencastStatus::Unsupported {
                compositor: Compositor::Sway,
                reason: "sway IPC does not report screen shares".into(),
            }),
            Compositor::Niri | Compositor::Roadbed => parse_niri_casts(&niri_q(&sock, "Casts")?),
        }
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

/// The screen casts niri runs, told as they start and stop instead of asked
/// for: [`screencasting`] says whether this compositor can
/// ([`ScreencastStatus::Active`] or [`ScreencastStatus::Inactive`]).
#[cfg(unix)]
#[derive(Debug)]
pub struct CastEvents {
    reader: std::io::BufReader<std::os::unix::net::UnixStream>,
    on: std::collections::BTreeSet<u64>,
    line: Vec<u8>,
}

#[cfg(unix)]
impl CastEvents {
    /// Connects to the running niri. Its first event says what runs now.
    pub fn open() -> Result<CastEvents> {
        match active()? {
            (Compositor::Niri | Compositor::Roadbed, sock) => CastEvents::open_at(&sock),
            (compositor, _) => Err(Error::Unsupported {
                compositor,
                capability: "cast events",
                detail: "only niri sends them",
            }),
        }
    }

    fn open_at(sock: &Path) -> Result<CastEvents> {
        let stream = niri::event_stream_at(sock)
            .map_err(|e| Error::Ipc(format!("niri event stream: {e:#}")))?;
        // niri says what runs at once. One that accepts and then says nothing
        // is stuck, and only a quiet spell after that is normal.
        stream
            .set_read_timeout(Some(crate::ipc::TIMEOUT))
            .map_err(|e| Error::Ipc(format!("niri event stream: {e}")))?;
        Ok(CastEvents {
            reader: std::io::BufReader::new(stream),
            on: Default::default(),
            line: vec![],
        })
    }

    /// Waits for the next event about casts and says whether any copies the
    /// screen now. An error means the stream is over; it says nothing about
    /// the casts.
    pub fn next_active(&mut self) -> Result<bool> {
        use std::io::{BufRead, Read};
        loop {
            self.line.clear();
            let n = self
                .reader
                .by_ref()
                .take(crate::ipc::MAX_REPLY)
                .read_until(b'\n', &mut self.line)
                .map_err(|e| Error::Ipc(format!("niri event stream: {e}")))?;
            if n == 0 {
                return Err(Error::Ipc("niri closed its event stream".into()));
            }
            if apply_niri_cast_event(&String::from_utf8_lossy(&self.line), &mut self.on)? {
                self.reader
                    .get_ref()
                    .set_read_timeout(None)
                    .map_err(|e| Error::Ipc(format!("niri event stream: {e}")))?;
                return Ok(!self.on.is_empty());
            }
        }
    }
}

/// Reports whether the compositor session is locked.
pub fn session_locked() -> Result<bool> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        session_locked_at(kind, &sock)
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

#[cfg(unix)]
fn session_locked_at(kind: Compositor, sock: &Path) -> Result<bool> {
    match kind {
        Compositor::Hyprland => hypr::parse_locked(&hypr_q(sock, "j/locked")?),
        Compositor::Sway => Err(Error::Unsupported {
            compositor: Compositor::Sway,
            capability: "session lock query",
            detail: "sway IPC does not expose session lock state",
        }),
        Compositor::Roadbed => match crate::roadbed::info_at(sock) {
            Ok(info) => Ok(info.locked),
            Err(_) => Err(Error::Unsupported {
                compositor: Compositor::Roadbed,
                capability: "session lock query",
                detail: "this roadbed version does not expose session lock state",
            }),
        },
        Compositor::Niri => Err(Error::Unsupported {
            compositor: Compositor::Niri,
            capability: "session lock query",
            detail: "niri IPC does not expose session lock state",
        }),
    }
}

/// Reports whether the compositor focuses windows on `xdg_activation_v1` requests.
pub fn honors_activation() -> Result<bool> {
    #[cfg(unix)]
    {
        let (kind, sock) = active()?;
        honors_activation_at(kind, &sock)
    }
    #[cfg(not(unix))]
    {
        Err(Error::NoCompositor)
    }
}

#[cfg(unix)]
fn honors_activation_at(kind: Compositor, sock: &Path) -> Result<bool> {
    match kind {
        Compositor::Hyprland => {
            let raw = hypr_q(sock, "j/getoption misc:focus_on_activate")?;
            hypr::parse_focus_on_activate(&raw)
                .ok_or_else(|| Error::Parse("Hyprland j/getoption misc:focus_on_activate".into()))
        }
        Compositor::Sway => Err(Error::Unsupported {
            compositor: Compositor::Sway,
            capability: "activation focus policy query",
            detail: "sway IPC does not expose focus_on_activate policy",
        }),
        Compositor::Roadbed => match crate::roadbed::info_at(sock) {
            Ok(info) => Ok(info.honors_activation),
            Err(_) => Err(Error::Unsupported {
                compositor: Compositor::Roadbed,
                capability: "activation focus policy query",
                detail: "this roadbed version does not expose activation focus policy",
            }),
        },
        Compositor::Niri => Err(Error::Unsupported {
            compositor: Compositor::Niri,
            capability: "activation focus policy query",
            detail: "niri IPC does not expose focus_on_activate policy",
        }),
    }
}

#[cfg(unix)]
fn resolve_target(target: &WindowTarget, sock: &Path, kind: Compositor) -> Result<String> {
    match target {
        WindowTarget::Id(id) => Ok(id.clone()),
        WindowTarget::AppId(app) => {
            let list = windows_at(sock, kind)?;
            select_window_by_app_id(&list, app)
                .map(|w| w.id.clone())
                .ok_or_else(|| Error::NotFound(format!("window with app_id {app:?}")))
        }
        WindowTarget::Pid(pid) => {
            if *pid <= 0 {
                return Err(Error::NotFound(format!("invalid pid {pid}")));
            }
            let list = windows_at(sock, kind)?;
            select_window_by_pid(&list, *pid)
                .map(|w| w.id.clone())
                .ok_or_else(|| Error::NotFound(format!("window with pid {pid}")))
        }
    }
}

#[cfg(unix)]
fn windows_at(sock: &Path, kind: Compositor) -> Result<Vec<Window>> {
    match kind {
        Compositor::Hyprland => parse_hypr_windows(&hypr_q(sock, "j/clients")?),
        Compositor::Sway => parse_sway_windows(&sway_q(sock, sway::GET_TREE)?),
        Compositor::Niri => {
            let wins = niri_q(sock, "Windows")?;
            let ws = niri_q(sock, "Workspaces").unwrap_or_default();
            let outs = if niri_windows_have_pos(&wins) {
                niri_q(sock, "Outputs").unwrap_or_default()
            } else {
                String::new()
            };
            parse_niri_windows(&wins, &ws, &outs)
        }
        Compositor::Roadbed => {
            let wins = niri_q(sock, "Windows")?;
            let ws = niri_q(sock, "Workspaces").unwrap_or_default();
            let outs = if niri_windows_have_pos(&wins) {
                niri_q(sock, "Outputs").unwrap_or_default()
            } else {
                String::new()
            };
            let mut list = parse_niri_windows(&wins, &ws, &outs)?;
            if let Ok(rects) = crate::roadbed::window_rects_at(sock) {
                merge_roadbed_window_rects(&mut list, &rects);
            }
            Ok(list)
        }
    }
}

#[cfg(any(unix, test))]
fn merge_roadbed_window_rects(windows: &mut [Window], rects: &[crate::roadbed::RoadbedWindowRect]) {
    let by_id: BTreeMap<u64, &crate::roadbed::RoadbedWindowRect> =
        rects.iter().map(|r| (r.window_id, r)).collect();
    for w in windows {
        if !w.visible {
            continue;
        }
        let Ok(id) = w.id.parse::<u64>() else {
            continue;
        };
        if let Some(r) = by_id.get(&id)
            && r.width > 0.0
            && r.height > 0.0
        {
            w.x = r.x;
            w.y = r.y;
            w.width = r.width;
            w.height = r.height;
            w.has_geometry = true;
            if w.monitor.is_none() && !r.output.is_empty() {
                w.monitor = Some(r.output.clone());
            }
        }
    }
}

#[cfg(any(unix, test))]
fn focus_rank(w: &Window) -> (u8, i64) {
    match w.focus_history_id {
        Some(h) if h >= 0 => (0, h),
        _ if w.focused => (0, 0),
        _ => (1, 0),
    }
}

#[cfg(any(unix, test))]
fn select_window_by_app_id<'a>(windows: &'a [Window], app_id: &str) -> Option<&'a Window> {
    let needle = app_id.trim();
    if needle.is_empty() {
        return None;
    }
    windows
        .iter()
        .filter(|w| w.mapped && !w.hidden && !w.id.is_empty())
        .filter(|w| {
            w.app_id.eq_ignore_ascii_case(needle) || w.initial_app_id.eq_ignore_ascii_case(needle)
        })
        .min_by_key(|w| focus_rank(w))
}

#[cfg(any(unix, test))]
fn select_window_by_pid(windows: &[Window], pid: i64) -> Option<&Window> {
    windows
        .iter()
        .filter(|w| w.mapped && !w.hidden && !w.id.is_empty() && w.pid == Some(pid))
        .min_by_key(|w| focus_rank(w))
}

#[cfg(unix)]
fn check_hypr_addr(addr: &str) -> Result<&str> {
    let trimmed = addr.trim();
    if hypr::valid_address(trimmed) {
        Ok(trimmed)
    } else {
        Err(Error::Ipc(format!(
            "invalid Hyprland window address: {addr:?}"
        )))
    }
}

#[cfg(unix)]
fn parse_numeric_id(id: &str, label: &str) -> Result<u64> {
    id.trim()
        .parse::<u64>()
        .map_err(|_| Error::Ipc(format!("invalid {label}: {id:?}")))
}

#[cfg(unix)]
fn validate_workspace_ref(ws: &WorkspaceRef) -> Result<()> {
    if let WorkspaceRef::Name(name) = ws {
        if name.trim().is_empty() {
            return Err(Error::Ipc("workspace name cannot be empty".into()));
        }
        if name.chars().any(|c| matches!(c, '\0' | '\n' | '\r')) {
            return Err(Error::Ipc(
                "workspace name cannot contain control characters".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn lua_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(unix)]
fn hypr_workspace_args(ws: &WorkspaceRef) -> (String, String) {
    match ws {
        WorkspaceRef::Id(id) => (id.to_string(), id.to_string()),
        WorkspaceRef::Name(name) => {
            let trimmed = name.trim();
            let full = if trimmed.starts_with("name:") || trimmed.starts_with("special:") {
                trimmed.to_owned()
            } else {
                format!("name:{trimmed}")
            };
            (lua_quote(&full), full)
        }
    }
}

#[cfg(unix)]
fn sway_workspace_arg(ws: &WorkspaceRef) -> String {
    match ws {
        WorkspaceRef::Id(id) => format!("number {id}"),
        WorkspaceRef::Name(name) => lua_quote(name.trim()),
    }
}

#[cfg(any(unix, test))]
fn niri_workspace_ref(ws: &WorkspaceRef) -> Result<serde_json::Value> {
    match ws {
        WorkspaceRef::Id(id) => {
            let idx = u8::try_from(*id).ok().filter(|n| *n >= 1).ok_or_else(|| {
                Error::Ipc(format!("niri workspace index must be in 1..=255, got {id}"))
            })?;
            Ok(serde_json::json!({ "Index": idx }))
        }
        WorkspaceRef::Name(name) => Ok(serde_json::json!({ "Name": name.trim() })),
    }
}

#[cfg(unix)]
fn niri_resolve_workspace_ref(sock: &Path, ws: &WorkspaceRef) -> Result<serde_json::Value> {
    if matches!(ws, WorkspaceRef::Name(_)) {
        return niri_workspace_ref(ws);
    }
    let Ok(json) = niri_q(sock, "Workspaces") else {
        return niri_workspace_ref(ws);
    };
    let Ok(raw_ws) = parsers::parse_niri_raw_workspaces(&json) else {
        return niri_workspace_ref(ws);
    };
    parsers::resolve_niri_workspace_ref_from(ws, &raw_ws)
}

// ---------------------------------------------------------------- Hyprland

#[cfg(any(unix, test))]
mod parsers {
    use super::*;

    #[derive(Debug, Deserialize, Default)]
    #[serde(default)]
    struct HyprWsRef {
        id: i64,
        name: String,
    }

    #[derive(Debug, Deserialize)]
    struct HyprMonitorRaw {
        #[serde(default)]
        id: Option<i64>,
        name: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        #[serde(default = "one")]
        scale: f64,
        #[serde(default)]
        transform: i64,
        #[serde(default)]
        reserved: Vec<f64>,
        #[serde(default)]
        focused: bool,
        #[serde(default)]
        disabled: bool,
        #[serde(default, rename = "activeWorkspace")]
        active_workspace: Option<HyprWsRef>,
        #[serde(default, rename = "specialWorkspace")]
        special_workspace: Option<HyprWsRef>,
    }

    fn one() -> f64 {
        1.0
    }

    #[cfg(unix)]
    #[derive(Debug, Deserialize)]
    struct HyprOutputInfoRaw {
        name: String,
        #[serde(default)]
        make: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        serial: String,
        #[serde(default, rename = "physicalWidth")]
        physical_width: u32,
        #[serde(default, rename = "physicalHeight")]
        physical_height: u32,
        #[serde(default)]
        x: i32,
        #[serde(default)]
        y: i32,
        #[serde(default)]
        width: u32,
        #[serde(default)]
        height: u32,
        #[serde(default = "one")]
        scale: f64,
        #[serde(default)]
        transform: i64,
        #[serde(default, rename = "refreshRate")]
        refresh_rate: f64,
        #[serde(default)]
        focused: bool,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        vrr: bool,
        #[serde(default, rename = "availableModes")]
        available_modes: Vec<String>,
    }

    #[cfg(unix)]
    pub(crate) fn parse_hypr_output_infos(json: &str) -> Result<Vec<OutputInfo>> {
        let raw: Vec<HyprOutputInfoRaw> = serde_json::from_str(json)
            .map_err(|e| Error::Parse(format!("Hyprland monitors: {e}")))?;
        let mut out: Vec<OutputInfo> = raw
            .into_iter()
            .map(|m| {
                let cur_mhz = (m.refresh_rate * 1000.0).round() as u32;
                let modes: Vec<OutputMode> = m
                    .available_modes
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, s)| {
                        let (w, h, r) = OutputMode::parse_spec(s)?;
                        let refresh_mhz = r.unwrap_or(0);
                        let current =
                            w == m.width && h == m.height && refresh_mhz.abs_diff(cur_mhz) <= 10;
                        Some(OutputMode {
                            width: w,
                            height: h,
                            refresh_mhz,
                            preferred: idx == 0,
                            current,
                        })
                    })
                    .collect();
                let physical_mm = (m.physical_width > 0 && m.physical_height > 0)
                    .then_some([m.physical_width, m.physical_height]);
                let serial = (!m.serial.trim().is_empty()).then_some(m.serial);
                OutputInfo {
                    name: m.name,
                    make: m.make,
                    model: m.model,
                    serial,
                    physical_mm,
                    enabled: !m.disabled,
                    focused: m.focused,
                    x: m.x,
                    y: m.y,
                    width: m.width,
                    height: m.height,
                    scale: if m.scale > 0.0 { m.scale } else { 1.0 },
                    transform: OutputTransform::parse(&m.transform.to_string()),
                    vrr_supported: true,
                    vrr_enabled: m.vrr,
                    modes,
                }
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    pub(crate) fn parse_hypr_monitors(json: &str) -> Result<Vec<Monitor>> {
        let raw: Vec<HyprMonitorRaw> = serde_json::from_str(json)
            .map_err(|e| Error::Parse(format!("Hyprland monitors: {e}")))?;
        Ok(raw
            .into_iter()
            .filter(|m| !m.disabled && m.width > 0.0 && m.height > 0.0)
            .map(|m| {
                let helper = hypr::Monitor {
                    name: m.name.clone(),
                    x: m.x,
                    y: m.y,
                    width: m.width,
                    height: m.height,
                    scale: m.scale,
                    transform: m.transform,
                    reserved: m.reserved.clone(),
                    focused: m.focused,
                };
                let (width, height) = helper.logical();
                let mut reserved = [0.0; 4];
                for (i, v) in m.reserved.iter().take(4).enumerate() {
                    reserved[i] = *v;
                }
                let active_workspace = m
                    .active_workspace
                    .filter(|w| w.id != 0 || !w.name.is_empty())
                    .map(|w| WorkspaceTag {
                        id: w.id,
                        name: w.name,
                    });
                let special_workspace =
                    m.special_workspace
                        .filter(|w| w.id != 0)
                        .map(|w| WorkspaceTag {
                            id: w.id,
                            name: w.name,
                        });
                Monitor {
                    id: m.id,
                    name: m.name,
                    x: m.x,
                    y: m.y,
                    width,
                    height,
                    scale: if m.scale > 0.0 { m.scale } else { 1.0 },
                    reserved,
                    focused: m.focused,
                    active_workspace,
                    special_workspace,
                }
            })
            .collect())
    }

    #[derive(Debug, Deserialize, Default)]
    #[serde(default)]
    struct HyprWorkspaceRaw {
        id: i64,
        name: String,
        monitor: String,
        windows: usize,
        #[serde(rename = "hasfullscreen")]
        has_fullscreen: bool,
        #[serde(rename = "lastwindowtitle")]
        last_window_title: String,
        #[serde(rename = "tiledLayout")]
        tiled_layout: String,
    }

    impl HyprWorkspaceRaw {
        fn into_workspace(self, active: bool, focused: bool) -> Workspace {
            Workspace {
                id: self.id,
                name: self.name,
                monitor: self.monitor,
                windows: self.windows,
                active,
                focused,
                urgent: false,
                has_fullscreen: self.has_fullscreen,
                last_window_title: self.last_window_title,
                tiled_layout: self.tiled_layout,
                opaque_id: None,
            }
        }
    }

    pub(crate) fn parse_hypr_workspaces(
        ws_json: &str,
        monitors_json: &str,
    ) -> Result<Vec<Workspace>> {
        let raw: Vec<HyprWorkspaceRaw> = serde_json::from_str(ws_json)
            .map_err(|e| Error::Parse(format!("Hyprland workspaces: {e}")))?;
        let mons = parse_hypr_monitors(monitors_json).unwrap_or_default();
        let mut out: Vec<Workspace> = raw
            .into_iter()
            .map(|w| {
                let active = mons.iter().any(|m| {
                    m.name == w.monitor
                        && (m.active_workspace.as_ref().is_some_and(|a| a.id == w.id)
                            || m.special_workspace.as_ref().is_some_and(|s| s.id == w.id))
                });
                let focused = mons.iter().any(|m| {
                    m.focused
                        && m.name == w.monitor
                        && m.active_workspace.as_ref().is_some_and(|a| a.id == w.id)
                });
                w.into_workspace(active, focused)
            })
            .collect();
        out.sort_by_key(|w| w.id);
        Ok(out)
    }

    pub(crate) fn parse_hypr_active_workspace(json: &str) -> Result<Option<Workspace>> {
        let trimmed = json.trim();
        if trimmed.is_empty() || trimmed == "{}" {
            return Ok(None);
        }
        let raw: HyprWorkspaceRaw = serde_json::from_str(trimmed)
            .map_err(|e| Error::Parse(format!("Hyprland activeworkspace: {e}")))?;
        if raw.id == 0 && raw.name.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw.into_workspace(true, true)))
    }

    #[derive(Debug, Deserialize, Default)]
    #[serde(default, rename_all = "camelCase")]
    struct HyprClientRaw {
        address: String,
        mapped: bool,
        hidden: bool,
        visible: Option<bool>,
        at: [f64; 2],
        size: [f64; 2],
        workspace: HyprWsRef,
        monitor: Option<i64>,
        floating: bool,
        pinned: bool,
        fullscreen: serde_json::Value,
        class: String,
        title: String,
        initial_class: String,
        pid: Option<i64>,
        #[serde(rename = "focusHistoryID")]
        focus_history_id: i64,
    }

    impl HyprClientRaw {
        fn into_window(self, fallback_focused: bool) -> Window {
            let initial_app_id = if self.initial_class.is_empty() {
                self.class.clone()
            } else {
                self.initial_class
            };
            let fullscreen = match &self.fullscreen {
                serde_json::Value::Bool(b) => *b,
                serde_json::Value::Number(n) => n.as_i64().unwrap_or(0) > 0,
                _ => false,
            };
            let has_geometry = self.size[0] > 0.0 && self.size[1] > 0.0;
            let visible = self.visible.unwrap_or(self.mapped && !self.hidden);
            let focused =
                fallback_focused || (self.mapped && !self.hidden && self.focus_history_id == 0);
            Window {
                id: self.address,
                app_id: self.class,
                initial_app_id,
                title: self.title,
                pid: self.pid.filter(|p| *p > 0),
                workspace_id: self.workspace.id,
                workspace_name: self.workspace.name,
                monitor: None,
                monitor_id: self.monitor,
                x: self.at[0],
                y: self.at[1],
                width: self.size[0],
                height: self.size[1],
                has_geometry,
                mapped: self.mapped,
                hidden: self.hidden,
                visible,
                focused,
                floating: self.floating,
                pinned: self.pinned,
                fullscreen,
                urgent: false,
                focus_history_id: Some(self.focus_history_id),
            }
        }
    }

    pub(crate) fn parse_hypr_windows(json: &str) -> Result<Vec<Window>> {
        let raw: Vec<HyprClientRaw> = serde_json::from_str(json)
            .map_err(|e| Error::Parse(format!("Hyprland clients: {e}")))?;
        Ok(raw.into_iter().map(|c| c.into_window(false)).collect())
    }

    pub(crate) fn parse_hypr_active_window(json: &str) -> Result<Option<Window>> {
        let trimmed = json.trim();
        if trimmed.is_empty() || trimmed == "{}" {
            return Ok(None);
        }
        let raw: HyprClientRaw = serde_json::from_str(trimmed)
            .map_err(|e| Error::Parse(format!("Hyprland activewindow: {e}")))?;
        if raw.address.is_empty() && raw.title.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw.into_window(true)))
    }

    #[derive(Debug, Deserialize, Default)]
    #[serde(default)]
    struct HyprBindRaw {
        modmask: u32,
        key: String,
        keycode: u32,
        description: String,
        has_description: bool,
        mouse: bool,
        release: bool,
        repeat: bool,
        locked: bool,
        submap: String,
        dispatcher: String,
        arg: String,
    }

    pub(crate) fn parse_hypr_binds(
        json: &str,
        lua: &BTreeMap<String, String>,
    ) -> Result<Vec<Bind>> {
        let raw: Vec<HyprBindRaw> =
            serde_json::from_str(json).map_err(|e| Error::Parse(format!("Hyprland binds: {e}")))?;
        Ok(raw
            .into_iter()
            .map(|b| {
                let lua_dispatch = if !b.description.is_empty() {
                    lua.get(&b.description).cloned()
                } else {
                    None
                };
                Bind {
                    modmask: b.modmask,
                    key: b.key,
                    keycode: b.keycode,
                    description: b.description,
                    has_description: b.has_description,
                    mouse: b.mouse,
                    release: b.release,
                    repeat: b.repeat,
                    locked: b.locked,
                    submap: b.submap,
                    dispatcher: b.dispatcher,
                    arg: b.arg,
                    lua_dispatch,
                    argv: None,
                }
            })
            .collect())
    }

    // ---------------------------------------------------------------- sway

    #[derive(Debug, Deserialize)]
    struct SwayOutputRaw {
        #[serde(default)]
        id: Option<i64>,
        name: String,
        #[serde(default)]
        active: bool,
        #[serde(default)]
        focused: bool,
        #[serde(default = "one")]
        scale: f64,
        rect: sway::SwayRect,
        #[serde(default)]
        current_workspace: Option<String>,
    }

    #[derive(Debug, Deserialize)]
    struct SwayWsRaw {
        #[serde(default)]
        num: i64,
        name: String,
        #[serde(default)]
        output: String,
        #[serde(default)]
        focused: bool,
        #[serde(default)]
        visible: bool,
        #[serde(default)]
        urgent: bool,
        rect: sway::SwayRect,
    }

    #[derive(Debug, Deserialize, Default)]
    #[serde(default)]
    struct SwayWinProps {
        class: Option<String>,
        instance: Option<String>,
        title: Option<String>,
    }

    #[derive(Debug, Deserialize, Default)]
    #[serde(default)]
    struct SwayNode {
        id: i64,
        #[serde(rename = "type")]
        kind: String,
        name: Option<String>,
        app_id: Option<String>,
        window_properties: Option<SwayWinProps>,
        pid: Option<i64>,
        num: Option<i64>,
        visible: Option<bool>,
        focused: bool,
        urgent: bool,
        sticky: bool,
        fullscreen_mode: i64,
        rect: Option<sway::SwayRect>,
        nodes: Vec<SwayNode>,
        floating_nodes: Vec<SwayNode>,
    }

    #[derive(Debug, Deserialize)]
    struct SwayModeRaw {
        width: u32,
        height: u32,
        #[serde(default)]
        refresh: u32,
    }

    #[derive(Debug, Deserialize)]
    struct SwayOutputInfoRaw {
        name: String,
        #[serde(default)]
        make: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        serial: String,
        #[serde(default)]
        active: bool,
        #[serde(default)]
        focused: bool,
        #[serde(default = "one")]
        scale: f64,
        #[serde(default)]
        transform: Option<String>,
        #[serde(default)]
        adaptive_sync_status: Option<String>,
        #[serde(default)]
        rect: sway::SwayRect,
        #[serde(default)]
        modes: Vec<SwayModeRaw>,
        #[serde(default)]
        current_mode: Option<SwayModeRaw>,
    }

    pub(crate) fn parse_sway_output_infos(json: &str) -> Result<Vec<OutputInfo>> {
        let outputs: Vec<SwayOutputInfoRaw> =
            serde_json::from_str(json).map_err(|e| Error::Parse(format!("sway outputs: {e}")))?;
        let mut out: Vec<OutputInfo> = outputs
            .into_iter()
            .map(|o| {
                let cur = o.current_mode.as_ref();
                let modes: Vec<OutputMode> = o
                    .modes
                    .iter()
                    .enumerate()
                    .map(|(idx, m)| {
                        let current = cur.is_some_and(|c| {
                            c.width == m.width
                                && c.height == m.height
                                && c.refresh.abs_diff(m.refresh) <= 10
                        });
                        OutputMode {
                            width: m.width,
                            height: m.height,
                            refresh_mhz: m.refresh,
                            preferred: idx == 0,
                            current,
                        }
                    })
                    .collect();
                let transform = o
                    .transform
                    .as_deref()
                    .map_or(OutputTransform::Normal, OutputTransform::parse);
                let vrr_status = o.adaptive_sync_status.as_deref().unwrap_or("");
                let vrr_enabled = vrr_status.eq_ignore_ascii_case("enabled");
                let vrr_supported =
                    !vrr_status.is_empty() && !vrr_status.eq_ignore_ascii_case("unsupported");
                let serial = (!o.serial.trim().is_empty()).then_some(o.serial);
                let (width, height) = if let Some(c) = cur {
                    (c.width, c.height)
                } else {
                    (
                        o.rect.width.max(0.0).round() as u32,
                        o.rect.height.max(0.0).round() as u32,
                    )
                };
                OutputInfo {
                    name: o.name,
                    make: o.make,
                    model: o.model,
                    serial,
                    physical_mm: None,
                    enabled: o.active,
                    focused: o.focused,
                    x: o.rect.x.round() as i32,
                    y: o.rect.y.round() as i32,
                    width,
                    height,
                    scale: if o.scale > 0.0 { o.scale } else { 1.0 },
                    transform,
                    vrr_supported,
                    vrr_enabled,
                    modes,
                }
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    pub(crate) fn parse_sway_monitors(
        outputs_json: &str,
        workspaces_json: &str,
    ) -> Result<Vec<Monitor>> {
        let outputs: Vec<SwayOutputRaw> = serde_json::from_str(outputs_json)
            .map_err(|e| Error::Parse(format!("sway outputs: {e}")))?;
        let workspaces: Vec<SwayWsRaw> = serde_json::from_str(workspaces_json).unwrap_or_default();
        Ok(outputs
            .into_iter()
            .filter(|o| o.active)
            .map(|o| {
                let cur_ws = o.current_workspace.as_deref().and_then(|n| {
                    workspaces
                        .iter()
                        .find(|w| w.output == o.name && w.name == n)
                });
                let reserved = cur_ws
                    .map(|w| sway::reserved_insets(o.rect, w.rect))
                    .unwrap_or([0.0; 4]);
                let active_workspace = cur_ws
                    .map(|w| WorkspaceTag {
                        id: w.num,
                        name: w.name.clone(),
                    })
                    .or_else(|| {
                        o.current_workspace.map(|name| WorkspaceTag {
                            id: name.parse::<i64>().unwrap_or(0),
                            name,
                        })
                    });
                Monitor {
                    id: o.id,
                    name: o.name,
                    x: o.rect.x,
                    y: o.rect.y,
                    width: o.rect.width,
                    height: o.rect.height,
                    scale: if o.scale > 0.0 { o.scale } else { 1.0 },
                    reserved,
                    focused: o.focused,
                    active_workspace,
                    special_workspace: None,
                }
            })
            .collect())
    }

    #[derive(Default)]
    struct SwayWsStats {
        windows: usize,
        has_fullscreen: bool,
        last_title: String,
        focused_title: Option<String>,
    }

    struct SwayWalkCtx<'a> {
        output: Option<&'a str>,
        ws_id: Option<i64>,
        ws_name: &'a str,
        ws_visible: bool,
        floating: bool,
        scratch: bool,
    }

    fn sway_node_app_id(node: &SwayNode) -> Option<String> {
        if let Some(app) = node.app_id.as_deref().filter(|s| !s.is_empty()) {
            return Some(app.to_owned());
        }
        let props = node.window_properties.as_ref()?;
        props
            .class
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| props.instance.as_deref().filter(|s| !s.is_empty()))
            .map(str::to_owned)
    }

    fn walk_sway_tree(
        node: &SwayNode,
        ctx: SwayWalkCtx<'_>,
        windows: &mut Vec<Window>,
        stats: &mut BTreeMap<i64, SwayWsStats>,
    ) {
        let output = if node.kind == "output" {
            node.name.as_deref()
        } else {
            ctx.output
        };
        let is_ws = node.kind == "workspace";
        let scratch = ctx.scratch || (is_ws && node.name.as_deref() == Some("__i3_scratch"));
        let ws_id = if scratch {
            Some(-1)
        } else if is_ws {
            node.num.or(ctx.ws_id)
        } else {
            ctx.ws_id
        };
        let ws_name = if is_ws {
            node.name.as_deref().unwrap_or("")
        } else {
            ctx.ws_name
        };
        let ws_visible = if scratch {
            false
        } else if is_ws {
            node.visible.unwrap_or(false)
        } else {
            ctx.ws_visible
        };

        let is_leaf = node.nodes.is_empty() && node.floating_nodes.is_empty();
        let is_window_kind = matches!(node.kind.as_str(), "con" | "floating_con");
        if is_window_kind
            && is_leaf
            && let Some(app_id) = sway_node_app_id(node)
        {
            let title = node
                .name
                .clone()
                .or_else(|| {
                    node.window_properties
                        .as_ref()
                        .and_then(|p| p.title.clone())
                })
                .unwrap_or_default();
            let rect = node.rect.unwrap_or_default();
            let has_geometry = rect.width > 0.0 && rect.height > 0.0;
            let resolved_ws_id = ws_id.unwrap_or(0);
            if !scratch && resolved_ws_id > 0 {
                let entry = stats.entry(resolved_ws_id).or_default();
                entry.windows += 1;
                if node.fullscreen_mode > 0 {
                    entry.has_fullscreen = true;
                }
                if node.focused {
                    entry.focused_title = Some(title.clone());
                } else if entry.last_title.is_empty() {
                    entry.last_title = title.clone();
                }
            }
            windows.push(Window {
                id: node.id.to_string(),
                initial_app_id: app_id.clone(),
                app_id,
                title,
                pid: node.pid.filter(|p| *p > 0),
                workspace_id: resolved_ws_id,
                workspace_name: ws_name.to_owned(),
                monitor: output.map(str::to_owned),
                monitor_id: None,
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
                has_geometry,
                mapped: true,
                hidden: scratch,
                visible: ws_visible && !scratch,
                focused: node.focused,
                floating: ctx.floating || node.kind == "floating_con",
                pinned: node.sticky,
                fullscreen: node.fullscreen_mode > 0,
                urgent: node.urgent,
                focus_history_id: node.focused.then_some(0),
            });
        }

        for child in &node.nodes {
            walk_sway_tree(
                child,
                SwayWalkCtx {
                    output,
                    ws_id,
                    ws_name,
                    ws_visible,
                    floating: ctx.floating,
                    scratch,
                },
                windows,
                stats,
            );
        }
        for child in &node.floating_nodes {
            walk_sway_tree(
                child,
                SwayWalkCtx {
                    output,
                    ws_id,
                    ws_name,
                    ws_visible,
                    floating: true,
                    scratch,
                },
                windows,
                stats,
            );
        }
    }

    pub(crate) fn parse_sway_workspaces(
        workspaces_json: &str,
        tree_json: &str,
    ) -> Result<Vec<Workspace>> {
        let raw_ws: Vec<SwayWsRaw> = serde_json::from_str(workspaces_json)
            .map_err(|e| Error::Parse(format!("sway workspaces: {e}")))?;
        let mut stats = BTreeMap::new();
        if let Ok(root) = serde_json::from_str::<SwayNode>(tree_json) {
            let mut windows = vec![];
            walk_sway_tree(
                &root,
                SwayWalkCtx {
                    output: None,
                    ws_id: None,
                    ws_name: "",
                    ws_visible: false,
                    floating: false,
                    scratch: false,
                },
                &mut windows,
                &mut stats,
            );
        }
        let mut out: Vec<Workspace> = raw_ws
            .into_iter()
            .filter(|w| w.num > 0)
            .map(|w| {
                let st = stats.remove(&w.num).unwrap_or_default();
                Workspace {
                    id: w.num,
                    name: w.name,
                    monitor: w.output,
                    windows: st.windows,
                    active: w.visible || w.focused,
                    focused: w.focused,
                    urgent: w.urgent,
                    has_fullscreen: st.has_fullscreen,
                    last_window_title: st.focused_title.unwrap_or(st.last_title),
                    tiled_layout: "sway".into(),
                    opaque_id: None,
                }
            })
            .collect();
        out.sort_by_key(|w| w.id);
        Ok(out)
    }

    pub(crate) fn parse_sway_active_workspace(workspaces_json: &str) -> Result<Option<Workspace>> {
        let raw_ws: Vec<SwayWsRaw> = serde_json::from_str(workspaces_json)
            .map_err(|e| Error::Parse(format!("sway workspaces: {e}")))?;
        Ok(raw_ws.into_iter().find(|w| w.focused).map(|w| Workspace {
            id: w.num,
            name: w.name,
            monitor: w.output,
            windows: 0,
            active: true,
            focused: true,
            urgent: w.urgent,
            has_fullscreen: false,
            last_window_title: String::new(),
            tiled_layout: "sway".into(),
            opaque_id: None,
        }))
    }

    pub(crate) fn parse_sway_windows(tree_json: &str) -> Result<Vec<Window>> {
        let root: SwayNode =
            serde_json::from_str(tree_json).map_err(|e| Error::Parse(format!("sway tree: {e}")))?;
        let mut windows = vec![];
        let mut stats = BTreeMap::new();
        walk_sway_tree(
            &root,
            SwayWalkCtx {
                output: None,
                ws_id: None,
                ws_name: "",
                ws_visible: false,
                floating: false,
                scratch: false,
            },
            &mut windows,
            &mut stats,
        );
        Ok(windows)
    }

    pub(crate) fn parse_sway_active_window(tree_json: &str) -> Result<Option<Window>> {
        Ok(parse_sway_windows(tree_json)?
            .into_iter()
            .find(|w| w.focused))
    }

    // ---------------------------------------------------------------- niri

    #[derive(Debug, Deserialize)]
    struct NiriLogical {
        #[serde(default)]
        x: f64,
        #[serde(default)]
        y: f64,
        width: f64,
        height: f64,
        #[serde(default = "one")]
        scale: f64,
    }

    #[derive(Debug, Deserialize)]
    struct NiriOutput {
        name: String,
        logical: Option<NiriLogical>,
    }

    #[derive(Debug, Deserialize)]
    pub(super) struct NiriWorkspace {
        id: u64,
        #[serde(default)]
        idx: i64,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        output: Option<String>,
        #[serde(default)]
        is_active: bool,
        #[serde(default)]
        is_focused: bool,
        #[serde(default)]
        is_urgent: bool,
    }

    #[derive(Debug, Deserialize, Default)]
    #[serde(default)]
    struct NiriTimestamp {
        secs: i64,
        nanos: u32,
    }

    #[derive(Debug, Deserialize, Default)]
    #[serde(default)]
    struct NiriWindowLayout {
        tile_pos_in_workspace_view: Option<[f64; 2]>,
        window_offset_in_tile: Option<[f64; 2]>,
        window_size: Option<[f64; 2]>,
        tile_size: Option<[f64; 2]>,
    }

    #[derive(Debug, Deserialize)]
    struct NiriWindow {
        id: u64,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        app_id: Option<String>,
        #[serde(default)]
        pid: Option<i64>,
        #[serde(default)]
        workspace_id: Option<u64>,
        #[serde(default)]
        is_focused: bool,
        #[serde(default)]
        is_floating: bool,
        #[serde(default)]
        is_urgent: bool,
        #[serde(default)]
        focus_timestamp: Option<NiriTimestamp>,
        #[serde(default)]
        layout: Option<NiriWindowLayout>,
    }

    #[derive(Debug, Deserialize)]
    struct NiriCast {
        #[serde(default)]
        stream_id: u64,
        #[serde(default)]
        is_active: bool,
        #[serde(default)]
        target: serde_json::Value,
    }

    impl NiriCast {
        /// It copies something now. A dynamic cast with no target yet
        /// (`{"Nothing":{}}`) shows nobody anything.
        fn shares(&self) -> bool {
            let nothing =
                self.target.as_str() == Some("Nothing") || self.target.get("Nothing").is_some();
            self.is_active && !nothing
        }
    }

    /// Applies one line of niri's event stream to the casts that copy
    /// something, by stream. False when the line is not about casts.
    pub(crate) fn apply_niri_cast_event(line: &str, on: &mut BTreeSet<u64>) -> Result<bool> {
        #[derive(Deserialize)]
        enum Event {
            CastsChanged { casts: Vec<NiriCast> },
            CastStartedOrChanged { cast: NiriCast },
            CastStopped { stream_id: u64 },
        }
        // Most events are about windows and long: do not parse those.
        if !line.trim_start().starts_with("{\"Cast") {
            return Ok(false);
        }
        let event =
            serde_json::from_str(line).map_err(|e| Error::Parse(format!("niri event: {e}")))?;
        match event {
            Event::CastsChanged { casts } => {
                *on = casts
                    .iter()
                    .filter(|c| c.shares())
                    .map(|c| c.stream_id)
                    .collect();
            }
            Event::CastStartedOrChanged { cast } if cast.shares() => {
                on.insert(cast.stream_id);
            }
            Event::CastStartedOrChanged { cast } => {
                on.remove(&cast.stream_id);
            }
            Event::CastStopped { stream_id } => {
                on.remove(&stream_id);
            }
        }
        Ok(true)
    }

    fn niri_ok_field<T: for<'de> Deserialize<'de>>(json: &str, key: &str) -> Result<T> {
        let v: serde_json::Value =
            serde_json::from_str(json).map_err(|e| Error::Parse(format!("niri {key}: {e}")))?;
        if let Some(err) = v.get("Err") {
            let msg = err
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| err.to_string());
            return Err(Error::Ipc(format!("niri: {msg}")));
        }
        let val = v
            .get("Ok")
            .and_then(|ok| ok.get(key))
            .ok_or_else(|| Error::Parse(format!("missing Ok.{key} in niri reply")))?;
        serde_json::from_value(val.clone()).map_err(|e| Error::Parse(format!("niri {key}: {e}")))
    }

    #[cfg(unix)]
    pub(super) fn niri_windows_have_pos(wins_json: &str) -> bool {
        niri_ok_field::<Vec<NiriWindow>>(wins_json, "Windows").is_ok_and(|wins| {
            wins.iter().any(|w| {
                w.layout
                    .as_ref()
                    .and_then(|l| l.tile_pos_in_workspace_view)
                    .is_some()
            })
        })
    }

    #[cfg(unix)]
    pub(super) fn niri_focused_has_workspace(fw_json: &str) -> bool {
        niri_ok_field::<Option<NiriWindow>>(fw_json, "FocusedWindow")
            .is_ok_and(|w| w.and_then(|w| w.workspace_id).is_some())
    }

    #[cfg(any(unix, test))]
    pub(super) fn parse_niri_raw_workspaces(workspaces_json: &str) -> Result<Vec<NiriWorkspace>> {
        niri_ok_field(workspaces_json, "Workspaces")
    }

    /// Assigns collision-free global integer ids to niri workspaces across all outputs.
    ///
    /// Workspaces whose trimmed name parses as a positive integer keep that number
    /// regardless of declaration order or per-output `idx`. Remaining workspaces
    /// (unnamed or non-numeric names) prefer `idx.max(1)` when free and otherwise
    /// receive the next unused integer above the highest id assigned so far.
    pub(super) fn resolve_niri_workspace_ids(raw_ws: &[NiriWorkspace]) -> BTreeMap<u64, i64> {
        let mut used: BTreeSet<i64> = BTreeSet::new();
        let mut out: BTreeMap<u64, i64> = BTreeMap::new();
        let mut rest: Vec<&NiriWorkspace> = Vec::new();

        let mut ordered: Vec<&NiriWorkspace> = raw_ws.iter().collect();
        ordered.sort_by_key(|w| (w.output.as_deref().unwrap_or(""), w.idx, w.id));

        for w in ordered {
            if let Some(n) = w
                .name
                .as_deref()
                .map(str::trim)
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|n| *n >= 1)
                && used.insert(n)
            {
                out.insert(w.id, n);
            } else {
                rest.push(w);
            }
        }

        for w in rest {
            let preferred = w.idx.max(1);
            let assigned = if used.insert(preferred) {
                preferred
            } else {
                let next = used.iter().next_back().copied().unwrap_or(0) + 1;
                used.insert(next);
                next
            };
            out.insert(w.id, assigned);
        }

        out
    }

    pub(super) fn resolve_niri_workspace_ref_from(
        ws: &WorkspaceRef,
        raw_ws: &[NiriWorkspace],
    ) -> Result<serde_json::Value> {
        match ws {
            WorkspaceRef::Name(_) => niri_workspace_ref(ws),
            WorkspaceRef::Id(target_id) => {
                let target_str = target_id.to_string();
                if let Some(w) = raw_ws
                    .iter()
                    .find(|w| w.name.as_deref().map(str::trim) == Some(target_str.as_str()))
                {
                    let name = w.name.as_deref().map(str::trim).unwrap_or(&target_str);
                    return Ok(serde_json::json!({ "Name": name }));
                }
                let id_map = resolve_niri_workspace_ids(raw_ws);
                if let Some(w) = raw_ws
                    .iter()
                    .find(|w| id_map.get(&w.id).copied() == Some(*target_id))
                {
                    let outputs: BTreeSet<&str> = raw_ws
                        .iter()
                        .filter_map(|item| item.output.as_deref())
                        .filter(|o| !o.is_empty())
                        .collect();
                    if w.idx != *target_id || outputs.len() > 1 {
                        return Ok(serde_json::json!({ "Id": w.id }));
                    }
                    return niri_workspace_ref(ws);
                }
                niri_workspace_ref(ws)
            }
        }
    }

    #[derive(Debug, Deserialize)]
    struct NiriModeRaw {
        width: u32,
        height: u32,
        refresh_rate: u32,
        #[serde(default)]
        is_preferred: bool,
    }

    #[derive(Debug, Deserialize)]
    struct NiriLogicalFull {
        #[serde(default)]
        x: i32,
        #[serde(default)]
        y: i32,
        #[serde(default = "one")]
        scale: f64,
        #[serde(default)]
        transform: Option<String>,
    }

    #[derive(Debug, Deserialize)]
    struct NiriOutputFull {
        name: String,
        #[serde(default)]
        make: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        serial: Option<String>,
        #[serde(default)]
        physical_size: Option<[u32; 2]>,
        #[serde(default)]
        modes: Vec<NiriModeRaw>,
        #[serde(default)]
        current_mode: Option<usize>,
        #[serde(default)]
        vrr_supported: bool,
        #[serde(default)]
        vrr_enabled: bool,
        #[serde(default)]
        logical: Option<NiriLogicalFull>,
    }

    pub(crate) fn parse_niri_output_infos(
        outputs_json: &str,
        workspaces_json: &str,
    ) -> Result<Vec<OutputInfo>> {
        let outs: BTreeMap<String, NiriOutputFull> = niri_ok_field(outputs_json, "Outputs")?;
        let ws: Vec<NiriWorkspace> =
            niri_ok_field(workspaces_json, "Workspaces").unwrap_or_default();
        let mut out: Vec<OutputInfo> = outs
            .into_values()
            .map(|o| {
                let modes: Vec<OutputMode> = o
                    .modes
                    .iter()
                    .enumerate()
                    .map(|(i, m)| OutputMode {
                        width: m.width,
                        height: m.height,
                        refresh_mhz: m.refresh_rate,
                        preferred: m.is_preferred,
                        current: o.current_mode == Some(i),
                    })
                    .collect();
                let cur_mode = o.current_mode.and_then(|i| o.modes.get(i));
                let enabled = o.logical.is_some() && cur_mode.is_some();
                let (x, y, scale, transform) = match o.logical {
                    Some(l) => (
                        l.x,
                        l.y,
                        if l.scale > 0.0 { l.scale } else { 1.0 },
                        l.transform
                            .as_deref()
                            .map_or(OutputTransform::Normal, OutputTransform::parse),
                    ),
                    None => (0, 0, 1.0, OutputTransform::Normal),
                };
                let (width, height) = cur_mode.map_or((0, 0), |m| (m.width, m.height));
                let focused = ws
                    .iter()
                    .any(|w| w.output.as_deref() == Some(o.name.as_str()) && w.is_focused);
                let physical_mm = o.physical_size.filter(|&[w, h]| w > 0 && h > 0);
                OutputInfo {
                    name: o.name,
                    make: o.make,
                    model: o.model,
                    serial: o.serial.filter(|s| !s.trim().is_empty()),
                    physical_mm,
                    enabled,
                    focused,
                    x,
                    y,
                    width,
                    height,
                    scale,
                    transform,
                    vrr_supported: o.vrr_supported,
                    vrr_enabled: o.vrr_enabled,
                    modes,
                }
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    pub(crate) fn parse_niri_monitors(
        outputs_json: &str,
        workspaces_json: &str,
    ) -> Result<Vec<Monitor>> {
        let outs: BTreeMap<String, NiriOutput> = niri_ok_field(outputs_json, "Outputs")?;
        let ws: Vec<NiriWorkspace> =
            niri_ok_field(workspaces_json, "Workspaces").unwrap_or_default();
        let id_map = resolve_niri_workspace_ids(&ws);
        Ok(outs
            .into_values()
            .filter_map(|o| {
                let l = o.logical?;
                let active_ws = ws
                    .iter()
                    .find(|w| w.output.as_deref() == Some(o.name.as_str()) && w.is_active)
                    .map(|w| {
                        let id = id_map.get(&w.id).copied().unwrap_or_else(|| w.idx.max(1));
                        WorkspaceTag {
                            id,
                            name: w.name.clone().unwrap_or_else(|| id.to_string()),
                        }
                    });
                let focused = ws
                    .iter()
                    .any(|w| w.output.as_deref() == Some(o.name.as_str()) && w.is_focused);
                Some(Monitor {
                    id: None,
                    name: o.name,
                    x: l.x,
                    y: l.y,
                    width: l.width,
                    height: l.height,
                    scale: if l.scale > 0.0 { l.scale } else { 1.0 },
                    reserved: [0.0; 4],
                    focused,
                    active_workspace: active_ws,
                    special_workspace: None,
                })
            })
            .collect())
    }

    pub(crate) fn parse_niri_workspaces(
        workspaces_json: &str,
        windows_json: &str,
    ) -> Result<Vec<Workspace>> {
        let raw_ws: Vec<NiriWorkspace> = niri_ok_field(workspaces_json, "Workspaces")?;
        let raw_wins: Vec<NiriWindow> = niri_ok_field(windows_json, "Windows").unwrap_or_default();
        let id_map = resolve_niri_workspace_ids(&raw_ws);
        let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
        let mut titles: BTreeMap<u64, (bool, String)> = BTreeMap::new();
        for win in raw_wins {
            if let Some(ws_id) = win.workspace_id {
                *counts.entry(ws_id).or_default() += 1;
                let title = win.title.unwrap_or_default();
                match titles.get(&ws_id) {
                    Some((true, _)) if !win.is_focused => {}
                    Some(_) if !win.is_focused => {}
                    _ => {
                        titles.insert(ws_id, (win.is_focused, title));
                    }
                }
            }
        }
        let mut out: Vec<Workspace> = raw_ws
            .into_iter()
            .map(|w| {
                let id = id_map.get(&w.id).copied().unwrap_or_else(|| w.idx.max(1));
                let last_window_title = titles.remove(&w.id).map(|(_, t)| t).unwrap_or_default();
                Workspace {
                    id,
                    name: w.name.unwrap_or_else(|| id.to_string()),
                    monitor: w.output.unwrap_or_default(),
                    windows: counts.get(&w.id).copied().unwrap_or(0),
                    active: w.is_active,
                    focused: w.is_focused,
                    urgent: w.is_urgent,
                    has_fullscreen: false,
                    last_window_title,
                    tiled_layout: "scrolling".into(),
                    opaque_id: Some(w.id),
                }
            })
            .collect();
        out.sort_by_key(|w| w.id);
        Ok(out)
    }

    pub(crate) fn parse_niri_active_workspace(workspaces_json: &str) -> Result<Option<Workspace>> {
        let raw_ws: Vec<NiriWorkspace> = niri_ok_field(workspaces_json, "Workspaces")?;
        let id_map = resolve_niri_workspace_ids(&raw_ws);
        Ok(raw_ws.into_iter().find(|w| w.is_focused).map(|w| {
            let id = id_map.get(&w.id).copied().unwrap_or_else(|| w.idx.max(1));
            Workspace {
                id,
                name: w.name.unwrap_or_else(|| id.to_string()),
                monitor: w.output.unwrap_or_default(),
                windows: 0,
                active: w.is_active,
                focused: true,
                urgent: w.is_urgent,
                has_fullscreen: false,
                last_window_title: String::new(),
                tiled_layout: "scrolling".into(),
                opaque_id: Some(w.id),
            }
        }))
    }

    fn niri_window_to_window(
        win: NiriWindow,
        ws_map: &BTreeMap<u64, &NiriWorkspace>,
        id_map: &BTreeMap<u64, i64>,
        out_map: &BTreeMap<String, &NiriOutput>,
        focus_history_id: Option<i64>,
    ) -> Window {
        let ws = win.workspace_id.and_then(|id| ws_map.get(&id).copied());
        let workspace_id = ws.map_or(1, |w| {
            id_map.get(&w.id).copied().unwrap_or_else(|| w.idx.max(1))
        });
        let workspace_name = ws
            .and_then(|w| w.name.clone())
            .unwrap_or_else(|| workspace_id.to_string());
        let monitor = ws.and_then(|w| w.output.clone());
        let visible = ws.is_some_and(|w| w.is_active);
        let out_origin = monitor
            .as_deref()
            .and_then(|name| out_map.get(name))
            .and_then(|o| o.logical.as_ref())
            .map_or((0.0, 0.0), |l| (l.x, l.y));
        let (x, y, width, height, has_geometry) = match &win.layout {
            Some(l) => {
                let size = l.window_size.or(l.tile_size).unwrap_or([0.0, 0.0]);
                if let Some(pos) = l.tile_pos_in_workspace_view {
                    let off = l.window_offset_in_tile.unwrap_or([0.0, 0.0]);
                    (
                        out_origin.0 + pos[0] + off[0],
                        out_origin.1 + pos[1] + off[1],
                        size[0],
                        size[1],
                        size[0] > 0.0 && size[1] > 0.0,
                    )
                } else {
                    (0.0, 0.0, size[0], size[1], false)
                }
            }
            None => (0.0, 0.0, 0.0, 0.0, false),
        };
        let app_id = win.app_id.unwrap_or_default();
        Window {
            id: win.id.to_string(),
            initial_app_id: app_id.clone(),
            app_id,
            title: win.title.unwrap_or_default(),
            pid: win.pid.filter(|p| *p > 0),
            workspace_id,
            workspace_name,
            monitor,
            monitor_id: None,
            x,
            y,
            width,
            height,
            has_geometry,
            mapped: true,
            hidden: false,
            visible,
            focused: win.is_focused,
            floating: win.is_floating,
            pinned: false,
            fullscreen: false,
            urgent: win.is_urgent,
            focus_history_id,
        }
    }

    pub(crate) fn parse_niri_windows(
        wins_json: &str,
        ws_json: &str,
        outputs_json: &str,
    ) -> Result<Vec<Window>> {
        let raw_wins: Vec<NiriWindow> = niri_ok_field(wins_json, "Windows")?;
        let raw_ws: Vec<NiriWorkspace> = niri_ok_field(ws_json, "Workspaces").unwrap_or_default();
        let raw_outs: BTreeMap<String, NiriOutput> =
            niri_ok_field(outputs_json, "Outputs").unwrap_or_default();
        let id_map = resolve_niri_workspace_ids(&raw_ws);
        let ws_map: BTreeMap<u64, &NiriWorkspace> = raw_ws.iter().map(|w| (w.id, w)).collect();
        let out_map: BTreeMap<String, &NiriOutput> =
            raw_outs.iter().map(|(k, v)| (k.clone(), v)).collect();

        // Rank focused window first (0), then descending focus_timestamp.
        let mut ranked: Vec<(usize, u8, i64, u32)> = raw_wins
            .iter()
            .enumerate()
            .map(|(i, w)| {
                if w.is_focused {
                    (i, 0, i64::MAX, u32::MAX)
                } else if let Some(ts) = &w.focus_timestamp {
                    (i, 1, ts.secs, ts.nanos)
                } else {
                    (i, 2, 0, 0)
                }
            })
            .collect();
        ranked.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| b.3.cmp(&a.3))
        });
        let mut hist = vec![None; raw_wins.len()];
        for (rank, (orig, tier, _, _)) in ranked.into_iter().enumerate() {
            if tier < 2 {
                hist[orig] = Some(rank as i64);
            }
        }

        Ok(raw_wins
            .into_iter()
            .enumerate()
            .map(|(i, w)| niri_window_to_window(w, &ws_map, &id_map, &out_map, hist[i]))
            .collect())
    }

    pub(crate) fn parse_niri_active_window(fw_json: &str, ws_json: &str) -> Result<Option<Window>> {
        let win: Option<NiriWindow> = niri_ok_field(fw_json, "FocusedWindow")?;
        let Some(win) = win else {
            return Ok(None);
        };
        let raw_ws: Vec<NiriWorkspace> = niri_ok_field(ws_json, "Workspaces").unwrap_or_default();
        let id_map = resolve_niri_workspace_ids(&raw_ws);
        let ws_map: BTreeMap<u64, &NiriWorkspace> = raw_ws.iter().map(|w| (w.id, w)).collect();
        let out_map = BTreeMap::new();
        Ok(Some(niri_window_to_window(
            win,
            &ws_map,
            &id_map,
            &out_map,
            Some(0),
        )))
    }

    pub(crate) fn parse_niri_casts(casts_json: &str) -> Result<ScreencastStatus> {
        let v: serde_json::Value = serde_json::from_str(casts_json)
            .map_err(|e| Error::Parse(format!("niri Casts: {e}")))?;
        if v.get("Err").is_some() {
            return Ok(ScreencastStatus::Unsupported {
                compositor: Compositor::Niri,
                reason: "this niri version does not support Casts IPC".into(),
            });
        }
        let casts: Vec<NiriCast> = niri_ok_field(casts_json, "Casts")?;
        let active = casts.into_iter().filter(NiriCast::shares).count();
        if active > 0 {
            Ok(ScreencastStatus::Active { count: active })
        } else {
            Ok(ScreencastStatus::Inactive)
        }
    }
}

#[cfg(any(unix, test))]
use parsers::*;

#[cfg(test)]
mod tests {
    use super::*;

    const HYPR_MONITORS: &str = include_str!("../fixtures/hypr-monitors.json");
    const HYPR_WORKSPACES: &str = include_str!("../fixtures/hypr-workspaces.json");
    const HYPR_CLIENTS: &str = include_str!("../fixtures/hypr-clients.json");
    const HYPR_BINDS: &str = include_str!("../fixtures/hypr-binds.json");
    const SWAY_OUTPUTS: &str = include_str!("../fixtures/sway-outputs.json");
    const SWAY_WORKSPACES: &str = include_str!("../fixtures/sway-workspaces.json");
    const SWAY_TREE: &str = include_str!("../fixtures/sway-tree.json");
    const NIRI_OUTPUTS: &str = include_str!("../fixtures/niri-outputs.json");
    const NIRI_WORKSPACES: &str = include_str!("../fixtures/niri-workspaces.json");
    const NIRI_WINDOWS: &str = include_str!("../fixtures/niri-windows.json");
    const NIRI_CASTS: &str = include_str!("../fixtures/niri-casts.json");

    #[test]
    fn parses_hyprland_fixtures() {
        let mons = parse_hypr_monitors(HYPR_MONITORS).unwrap();
        assert_eq!(mons.len(), 2);
        assert_eq!(mons[0].name, "DP-2");
        assert_eq!((mons[0].width, mons[0].height), (2560.0, 1440.0));
        assert_eq!(mons[0].reserved, [0.0, 0.0, 0.0, 44.0]);
        assert_eq!(mons[1].name, "DP-3");
        assert!(mons[1].focused);
        assert_eq!(mons[1].special_workspace.as_ref().unwrap().id, -98);

        let ws = parse_hypr_workspaces(HYPR_WORKSPACES, HYPR_MONITORS).unwrap();
        assert!(ws.iter().any(|w| w.id == 4 && w.focused && w.active));
        assert!(ws.iter().any(|w| w.id == 8 && w.active && !w.focused));
        assert_eq!(
            parse_hypr_active_workspace(r#"{"id":4,"name":"4","monitor":"DP-3","windows":1}"#)
                .unwrap()
                .unwrap()
                .id,
            4
        );
        assert!(parse_hypr_active_workspace("{}").unwrap().is_none());

        let wins = parse_hypr_windows(HYPR_CLIENTS).unwrap();
        assert_eq!(wins.len(), 2);
        assert_eq!(wins[0].app_id, "kitty");
        assert!(wins[0].focused);
        assert!(wins[0].has_geometry);
        assert!(!wins[1].fullscreen);
        assert_eq!(
            parse_hypr_active_window(
                r#"{"address":"0xaaa","mapped":true,"class":"kitty","title":"shell"}"#
            )
            .unwrap()
            .unwrap()
            .app_id,
            "kitty"
        );
        assert!(parse_hypr_active_window("{}").unwrap().is_none());

        let mut lua = BTreeMap::new();
        lua.insert(
            "Terminal · kitty shell console".into(),
            "hl.dsp.exec_cmd(\"kitty\")".into(),
        );
        let binds = parse_hypr_binds(HYPR_BINDS, &lua).unwrap();
        assert_eq!(binds.len(), 2);
        assert_eq!(
            binds[0].lua_dispatch.as_deref(),
            Some("hl.dsp.exec_cmd(\"kitty\")")
        );
        assert!(binds[1].lua_dispatch.is_none());
    }

    #[test]
    fn parses_sway_fixtures_including_xwayland_and_scratchpad() {
        let mons = parse_sway_monitors(SWAY_OUTPUTS, SWAY_WORKSPACES).unwrap();
        assert_eq!(mons.len(), 2);
        let wl2 = mons.iter().find(|m| m.name == "WL-2").unwrap();
        assert!(wl2.focused);
        assert_eq!(wl2.reserved, [0.0, 0.0, 0.0, 30.0]);

        let ws = parse_sway_workspaces(SWAY_WORKSPACES, SWAY_TREE).unwrap();
        assert_eq!(ws.len(), 2);
        let ws1 = ws.iter().find(|w| w.id == 1).unwrap();
        assert_eq!(ws1.windows, 2);
        assert!(ws1.has_fullscreen);
        assert_eq!(
            parse_sway_active_workspace(SWAY_WORKSPACES)
                .unwrap()
                .unwrap()
                .id,
            1
        );

        let wins = parse_sway_windows(SWAY_TREE).unwrap();
        assert_eq!(wins.len(), 4);
        assert!(wins.iter().any(|w| w.app_id == "kitty" && w.focused));
        assert!(wins.iter().any(|w| w.app_id == "Steam" && w.floating));
        let hidden = wins.iter().find(|w| w.app_id == "foot").unwrap();
        assert!(hidden.hidden && !hidden.visible && hidden.workspace_id == -1);
        assert_eq!(
            parse_sway_active_window(SWAY_TREE).unwrap().unwrap().app_id,
            "kitty"
        );
    }

    #[test]
    fn parses_niri_fixtures_and_casts() {
        let mons = parse_niri_monitors(NIRI_OUTPUTS, NIRI_WORKSPACES).unwrap();
        assert_eq!(mons.len(), 1);
        assert_eq!(mons[0].name, "DP-1");
        assert!(mons[0].focused);
        assert_eq!(mons[0].active_workspace.as_ref().unwrap().id, 1);

        let ws = parse_niri_workspaces(NIRI_WORKSPACES, NIRI_WINDOWS).unwrap();
        assert_eq!(ws.len(), 2);
        assert_eq!(ws[0].opaque_id, Some(10));
        assert_eq!(ws[0].windows, 2);
        assert_eq!(
            parse_niri_active_workspace(NIRI_WORKSPACES)
                .unwrap()
                .unwrap()
                .id,
            1
        );

        let wins = parse_niri_windows(NIRI_WINDOWS, NIRI_WORKSPACES, NIRI_OUTPUTS).unwrap();
        assert_eq!(wins.len(), 2);
        let focused = wins.iter().find(|w| w.focused).unwrap();
        assert_eq!(focused.focus_history_id, Some(0));
        assert!(focused.has_geometry);
        assert_eq!((focused.x, focused.y), (100.0, 40.0));
        let other = wins.iter().find(|w| !w.focused).unwrap();
        assert_eq!(other.focus_history_id, Some(1));
        assert!(!other.has_geometry);
        assert_eq!(
            parse_niri_active_window(
                r#"{"Ok":{"FocusedWindow":{"id":42,"app_id":"kitty","workspace_id":10,"is_focused":true}}}"#,
                NIRI_WORKSPACES
            )
            .unwrap()
            .unwrap()
            .id,
            "42"
        );
        assert!(
            parse_niri_active_window(r#"{"Ok":{"FocusedWindow":null}}"#, NIRI_WORKSPACES)
                .unwrap()
                .is_none()
        );

        assert_eq!(
            parse_niri_casts(NIRI_CASTS).unwrap(),
            ScreencastStatus::Active { count: 1 }
        );
        assert_eq!(
            parse_niri_casts(r#"{"Err":"unknown request"}"#).unwrap(),
            ScreencastStatus::Unsupported {
                compositor: Compositor::Niri,
                reason: "this niri version does not support Casts IPC".into(),
            }
        );
    }

    /// Lines as niri 26.04 writes them.
    #[test]
    fn follows_niris_cast_events() {
        let mut on = BTreeSet::new();
        let mut feed = |line: &str| {
            let about = apply_niri_cast_event(line, &mut on).unwrap();
            (about, on.len())
        };
        let cast = |id: u64, target: &str, active: bool| {
            format!(
                r#"{{"CastStartedOrChanged":{{"cast":{{"stream_id":{id},"session_id":{id},"kind":"WlrScreencopy","target":{target},"is_dynamic_target":false,"is_active":{active},"pid":7,"pw_node_id":null}}}}}}"#
            )
        };
        let output = r#"{"Output":{"name":"DP-1"}}"#;
        assert_eq!(feed(r#"{"Ok":"Handled"}"#), (false, 0));
        assert_eq!(feed(r#"{"CastsChanged":{"casts":[]}}"#), (true, 0));
        assert_eq!(feed(&cast(1, output, true)), (true, 1));
        assert_eq!(feed(&cast(2, r#"{"Nothing":{}}"#, true)), (true, 1));
        assert_eq!(feed(&cast(2, output, true)), (true, 2));
        assert_eq!(feed(&cast(1, output, false)), (true, 1));
        assert_eq!(
            feed(r#"{"WindowOpenedOrChanged":{"window":{"title":"{\"Cast"}}}"#),
            (false, 1)
        );
        assert_eq!(feed(r#"{"CastStopped":{"stream_id":2}}"#), (true, 0));
    }

    #[cfg(unix)]
    #[test]
    fn a_niri_that_accepts_and_says_nothing_is_given_up() {
        let dir = std::env::temp_dir().join(format!("ba-cast-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("niri.sock");
        let _ = std::fs::remove_file(&sock);
        let _held = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        assert!(CastEvents::open_at(&sock).unwrap().next_active().is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_niri_cast_of_nothing_is_no_share() {
        let casts = r#"{"Ok":{"Casts":[{"stream_id":1,"session_id":1,"kind":"PipeWire","target":{"Nothing":{}},"is_dynamic_target":true,"is_active":true,"pid":null,"pw_node_id":9}]}}"#;
        assert_eq!(parse_niri_casts(casts).unwrap(), ScreencastStatus::Inactive);
    }

    #[test]
    fn parses_niri_dual_output_named_and_unnamed_workspaces() {
        let outputs = r#"{"Ok":{"Outputs":{
            "DP-3":{"name":"DP-3","logical":{"x":0,"y":0,"width":2560,"height":1440,"scale":1.0}},
            "DP-2":{"name":"DP-2","logical":{"x":2560,"y":0,"width":2560,"height":1440,"scale":1.0}}
        }}}"#;
        let workspaces = r#"{"Ok":{"Workspaces":[
            {"id":1,"idx":1,"name":"1","output":"DP-3","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":2,"idx":2,"name":"4","output":"DP-3","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":3,"idx":3,"name":"5","output":"DP-3","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":4,"idx":4,"name":"6","output":"DP-3","is_active":true,"is_focused":true,"is_urgent":false},
            {"id":11,"idx":5,"name":null,"output":"DP-3","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":5,"idx":1,"name":"2","output":"DP-2","is_active":true,"is_focused":false,"is_urgent":false},
            {"id":6,"idx":2,"name":"3","output":"DP-2","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":7,"idx":3,"name":"7","output":"DP-2","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":8,"idx":4,"name":"8","output":"DP-2","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":9,"idx":5,"name":"9","output":"DP-2","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":10,"idx":6,"name":"10","output":"DP-2","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":12,"idx":7,"name":null,"output":"DP-2","is_active":false,"is_focused":false,"is_urgent":false}
        ]}}"#;
        let windows = r#"{"Ok":{"Windows":[
            {"id":100,"title":"Waybill","app_id":"io.github.nathanielinman.Waybill","pid":500,"workspace_id":4,"is_focused":true,"is_floating":false,"is_urgent":false},
            {"id":101,"title":"Slack","app_id":"slack","pid":501,"workspace_id":5,"is_focused":false,"is_floating":false,"is_urgent":false}
        ]}}"#;
        let focused = r#"{"Ok":{"FocusedWindow":{"id":100,"title":"Waybill","app_id":"io.github.nathanielinman.Waybill","pid":500,"workspace_id":4,"is_focused":true,"is_floating":false,"is_urgent":false}}}"#;

        let mons = parse_niri_monitors(outputs, workspaces).unwrap();
        let dp3 = mons.iter().find(|m| m.name == "DP-3").unwrap();
        let dp2 = mons.iter().find(|m| m.name == "DP-2").unwrap();
        assert_eq!(dp3.active_workspace.as_ref().unwrap().id, 6);
        assert_eq!(dp2.active_workspace.as_ref().unwrap().id, 2);

        let ws = parse_niri_workspaces(workspaces, windows).unwrap();
        let ids: Vec<i64> = ws.iter().map(|w| w.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(ws.iter().find(|w| w.id == 6).unwrap().windows, 1);
        assert_eq!(ws.iter().find(|w| w.id == 2).unwrap().windows, 1);
        assert_eq!(ws.iter().find(|w| w.id == 4).unwrap().windows, 0);

        let active = parse_niri_active_workspace(workspaces).unwrap().unwrap();
        assert_eq!((active.id, active.name.as_str()), (6, "6"));

        let wins = parse_niri_windows(windows, workspaces, outputs).unwrap();
        let wb = wins.iter().find(|w| w.id == "100").unwrap();
        assert_eq!((wb.workspace_id, wb.workspace_name.as_str()), (6, "6"));
        let sl = wins.iter().find(|w| w.id == "101").unwrap();
        assert_eq!((sl.workspace_id, sl.workspace_name.as_str()), (2, "2"));

        let aw = parse_niri_active_window(focused, workspaces)
            .unwrap()
            .unwrap();
        assert_eq!((aw.workspace_id, aw.workspace_name.as_str()), (6, "6"));

        let raw = parse_niri_raw_workspaces(workspaces).unwrap();
        assert_eq!(
            resolve_niri_workspace_ref_from(&WorkspaceRef::Id(6), &raw).unwrap(),
            serde_json::json!({ "Name": "6" })
        );
        assert_eq!(
            resolve_niri_workspace_ref_from(&WorkspaceRef::Id(2), &raw).unwrap(),
            serde_json::json!({ "Name": "2" })
        );
        assert_eq!(
            resolve_niri_workspace_ref_from(&WorkspaceRef::Id(12), &raw).unwrap(),
            serde_json::json!({ "Id": 11 })
        );

        let unnamed_dual = r#"{"Ok":{"Workspaces":[
            {"id":101,"idx":1,"name":null,"output":"DP-1","is_active":true,"is_focused":true,"is_urgent":false},
            {"id":102,"idx":2,"name":null,"output":"DP-1","is_active":false,"is_focused":false,"is_urgent":false},
            {"id":201,"idx":1,"name":null,"output":"DP-2","is_active":true,"is_focused":false,"is_urgent":false},
            {"id":202,"idx":2,"name":null,"output":"DP-2","is_active":false,"is_focused":false,"is_urgent":false}
        ]}}"#;
        let raw_u = parse_niri_raw_workspaces(unnamed_dual).unwrap();
        let map_u = resolve_niri_workspace_ids(&raw_u);
        assert_eq!(
            (map_u[&101], map_u[&102], map_u[&201], map_u[&202]),
            (1, 2, 3, 4)
        );
        assert_eq!(
            resolve_niri_workspace_ref_from(&WorkspaceRef::Id(3), &raw_u).unwrap(),
            serde_json::json!({ "Id": 201 })
        );
    }

    #[test]
    fn selects_targets_by_app_id_and_pid() {
        let wins = parse_hypr_windows(HYPR_CLIENTS).unwrap();
        assert_eq!(select_window_by_app_id(&wins, "KITTY").unwrap().id, "0xaaa");
        assert_eq!(select_window_by_pid(&wins, 200).unwrap().id, "0xbbb");
        assert!(select_window_by_app_id(&wins, "missing").is_none());
    }

    #[test]
    fn parses_workspace_refs_and_command_replies() {
        assert_eq!(WorkspaceRef::parse(" 3 "), WorkspaceRef::Id(3));
        assert_eq!(
            WorkspaceRef::parse("work"),
            WorkspaceRef::Name("work".into())
        );
        assert!(sway::parse_command_reply(r#"[{"success":true}]"#).is_ok());
        assert!(
            sway::parse_command_reply(r#"[{"success":false,"error":"no match"}]"#)
                .unwrap_err()
                .to_string()
                .contains("no match")
        );
        assert!(niri::parse_action_reply(r#"{"Ok":"Handled"}"#).is_ok());
        assert!(niri::parse_action_reply(r#"{"Err":"boom"}"#).is_err());
    }

    /// Runs `exit_session_at` against a compositor that answers each request
    /// with the next reply, hanging up on an empty one. Returns what it was
    /// asked.
    #[cfg(unix)]
    fn exit_with(kind: Compositor, replies: &'static [&'static [u8]]) -> (Result<()>, Vec<String>) {
        use std::io::{Read, Write};
        let dir = crate::testing::Scratch::new("exit");
        let path = dir.join("s.sock");
        let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let t = std::thread::spawn(move || {
            replies
                .iter()
                .map(|reply| {
                    let (mut s, _) = l.accept().unwrap();
                    let mut buf = [0u8; 256];
                    let n = s.read(&mut buf).unwrap();
                    s.write_all(reply).unwrap();
                    String::from_utf8_lossy(&buf[..n]).into_owned()
                })
                .collect()
        });
        let result = exit_session_at(kind, &path);
        (result, t.join().unwrap())
    }

    #[cfg(unix)]
    #[test]
    fn a_session_that_was_not_asked_to_end_is_an_error() {
        use std::io::Read;
        for kind in [Compositor::Hyprland, Compositor::Sway, Compositor::Niri] {
            let dir = crate::testing::Scratch::new("exit-gone");
            let path = dir.join("s.sock");
            let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
            // It dies with part of the request unread, which resets the
            // connection. All of it was sent.
            let t = std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                s.read_exact(&mut [0]).unwrap();
            });
            assert_eq!(exit_session_at(kind, &path), Ok(()), "{kind:?}");
            t.join().unwrap();
            // Its socket file is still there, with nobody behind it.
            let r = exit_session_at(kind, &path);
            assert!(matches!(r, Err(Error::Ipc(_))), "{kind:?}: {r:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn ends_a_hyprland_session() {
        let (r, asked) = exit_with(Compositor::Hyprland, &[b"ok"]);
        assert_eq!((r, asked), (Ok(()), vec!["dispatch hl.dsp.exit()".into()]));
        // Gone before it replied: not asked again.
        let (r, asked) = exit_with(Compositor::Hyprland, &[b""]);
        assert_eq!((r, asked.len()), (Ok(()), 1));
        let (r, asked) = exit_with(Compositor::Hyprland, &[b"Invalid dispatcher", b"ok"]);
        assert_eq!((r, asked[1].as_str()), (Ok(()), "dispatch exit"));
        let (r, _) = exit_with(Compositor::Hyprland, &[b"Invalid dispatcher", b"no"]);
        assert_eq!(r, Err(Error::Ipc("Hyprland: no".into())));
    }

    #[cfg(unix)]
    #[test]
    fn ends_a_niri_session() {
        let (r, asked) = exit_with(Compositor::Niri, &[b"{\"Ok\":\"Handled\"}\n"]);
        assert_eq!(r, Ok(()));
        assert_eq!(
            asked,
            ["{\"Action\":{\"Quit\":{\"skip_confirmation\":true}}}\n"]
        );
        assert_eq!(exit_with(Compositor::Niri, &[b""]).0, Ok(()));
        assert!(
            exit_with(Compositor::Niri, &[b"{\"Err\":\"no\"}\n"])
                .0
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn ends_a_sway_session() {
        // Gone before it replied.
        let (r, asked) = exit_with(Compositor::Sway, &[b""]);
        assert_eq!(r, Ok(()));
        let asked = asked[0].as_bytes();
        assert!(asked.starts_with(b"i3-ipc") && asked.ends_with(b"exit"));
        assert_eq!(asked.len(), 18);
    }

    #[test]
    fn parses_niri_output_infos_with_unknown_edid_and_disabled_output() {
        let outs = r#"{"Ok":{"Outputs":{
            "DP-2":{"name":"DP-2","make":"Samsung Electric Company","model":"LC49G95T","serial":"H4ZT301461","physical_size":[1190,340],"modes":[{"width":2560,"height":1440,"refresh_rate":59951,"is_preferred":true},{"width":2560,"height":1440,"refresh_rate":119998,"is_preferred":false}],"current_mode":0,"vrr_supported":false,"vrr_enabled":false,"logical":{"x":2560,"y":0,"width":2560,"height":1440,"scale":1.0,"transform":"Normal"}},
            "DP-3":{"name":"DP-3","make":"Unknown","model":"Unknown","serial":null,"physical_size":[1190,340],"modes":[{"width":2560,"height":1440,"refresh_rate":59951,"is_preferred":true}],"current_mode":0,"vrr_supported":false,"vrr_enabled":false,"logical":{"x":0,"y":0,"width":2560,"height":1440,"scale":1.0,"transform":"90"}},
            "HDMI-A-1":{"name":"HDMI-A-1","make":"LG","model":"TV","serial":"123","physical_size":[1210,680],"modes":[{"width":3840,"height":2160,"refresh_rate":60000,"is_preferred":true}],"current_mode":null,"vrr_supported":true,"vrr_enabled":false,"logical":null}
        }}}"#;
        let ws = r#"{"Ok":{"Workspaces":[{"id":1,"idx":1,"name":"1","output":"DP-3","is_active":true,"is_focused":true}]}}"#;
        let infos = parse_niri_output_infos(outs, ws).unwrap();
        assert_eq!(infos.len(), 3);
        let dp2 = infos.iter().find(|o| o.name == "DP-2").unwrap();
        assert!(dp2.enabled && !dp2.focused && dp2.serial.as_deref() == Some("H4ZT301461"));
        assert_eq!(dp2.modes.len(), 2);
        assert!(dp2.modes[0].current && dp2.modes[0].preferred);
        assert_eq!(dp2.modes[1].format_kdl(), "2560x1440@119.998");
        let dp3 = infos.iter().find(|o| o.name == "DP-3").unwrap();
        assert!(dp3.focused && dp3.serial.is_none());
        assert_eq!(dp3.transform, OutputTransform::Rotate90);
        assert!(dp3.transform.swaps_axes());
        let hdmi = infos.iter().find(|o| o.name == "HDMI-A-1").unwrap();
        assert!(!hdmi.enabled && hdmi.vrr_supported);
    }

    #[test]
    fn parses_sway_output_infos() {
        let outs = r#"[
            {"name":"DP-1","make":"Samsung","model":"G9","serial":"ABC","active":true,"focused":true,"scale":1.25,"transform":"normal","adaptive_sync_status":"disabled","rect":{"x":0,"y":0,"width":2048,"height":1152},"modes":[{"width":2560,"height":1440,"refresh":59951}],"current_mode":{"width":2560,"height":1440,"refresh":59951}},
            {"name":"HDMI-A-1","make":"LG","model":"C3","serial":"","active":false,"focused":false,"rect":{"x":0,"y":0,"width":0,"height":0},"modes":[{"width":3840,"height":2160,"refresh":120000}],"current_mode":null}
        ]"#;
        let infos = parse_sway_output_infos(outs).unwrap();
        assert_eq!(infos.len(), 2);
        assert!(infos[0].enabled && infos[0].vrr_supported && !infos[0].vrr_enabled);
        assert_eq!((infos[0].width, infos[0].height), (2560, 1440));
        assert!(!infos[1].enabled && infos[1].serial.is_none());
    }

    #[test]
    fn output_mode_and_transform_round_trip() {
        assert_eq!(
            OutputMode::parse_spec("2560x1440@59.951"),
            Some((2560, 1440, Some(59951)))
        );
        assert_eq!(
            OutputMode::parse_spec("1920x1080@60Hz"),
            Some((1920, 1080, Some(60000)))
        );
        assert_eq!(
            OutputMode::parse_spec("2560x1440"),
            Some((2560, 1440, None))
        );
        assert!(OutputMode::parse_spec("bogus").is_none());
        for t in OutputTransform::ALL {
            assert_eq!(OutputTransform::parse(t.kdl_name()), t);
            assert_eq!(OutputTransform::parse(t.niri_ipc_name()), t);
        }
    }

    #[test]
    fn merges_roadbed_window_rects_onto_visible_windows_only() {
        let wins_json = r#"{"Ok":{"Windows":[
            {"id":42,"title":"main.rs","app_id":"kitty","pid":300,"workspace_id":10,"is_focused":true,"is_floating":false,"is_urgent":false},
            {"id":43,"title":"Chat","app_id":"Slack","pid":301,"workspace_id":10,"is_focused":false,"is_floating":true,"is_urgent":false},
            {"id":44,"title":"Offscreen","app_id":"foot","pid":302,"workspace_id":20,"is_focused":false,"is_floating":false,"is_urgent":false}
        ]}}"#;
        let ws_json = r#"{"Ok":{"Workspaces":[
            {"id":10,"idx":1,"name":"1","output":"DP-2","is_active":true,"is_focused":true,"is_urgent":false},
            {"id":20,"idx":2,"name":"2","output":"DP-2","is_active":false,"is_focused":false,"is_urgent":false}
        ]}}"#;
        let mut wins = parse_niri_windows(wins_json, ws_json, "").unwrap();
        let rects = vec![
            crate::roadbed::RoadbedWindowRect {
                window_id: 43,
                app_id: "Slack".into(),
                title: "Chat".into(),
                output: "DP-2".into(),
                x: 2700.0,
                y: 120.0,
                width: 900.0,
                height: 700.0,
                floating: true,
                redaction: "none".into(),
            },
            crate::roadbed::RoadbedWindowRect {
                window_id: 44,
                app_id: "foot".into(),
                title: "Offscreen".into(),
                output: "DP-2".into(),
                x: 2600.0,
                y: 40.0,
                width: 800.0,
                height: 600.0,
                floating: false,
                redaction: "none".into(),
            },
        ];
        merge_roadbed_window_rects(&mut wins, &rects);
        let slack = wins.iter().find(|w| w.id == "43").unwrap();
        assert!(slack.has_geometry);
        assert_eq!(
            (slack.x, slack.y, slack.width, slack.height),
            (2700.0, 120.0, 900.0, 700.0)
        );
        let off = wins.iter().find(|w| w.id == "44").unwrap();
        assert!(!off.has_geometry);
        let kitty = wins.iter().find(|w| w.id == "42").unwrap();
        assert!(!kitty.has_geometry);
    }

    #[cfg(unix)]
    #[test]
    fn roadbed_windows_and_status_queries_use_roadbed_ipc_only() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        fn serve(
            name: &str,
            count: usize,
            handler: impl Fn(&str) -> &'static str + Send + 'static,
        ) -> (
            crate::testing::Scratch,
            PathBuf,
            std::thread::JoinHandle<Vec<String>>,
        ) {
            let dir = crate::testing::Scratch::new(name);
            let path = dir.join("s.sock");
            let l = UnixListener::bind(&path).unwrap();
            let h = std::thread::spawn(move || {
                let mut reqs = Vec::with_capacity(count);
                for _ in 0..count {
                    let (mut s, _) = l.accept().unwrap();
                    let mut line = String::new();
                    BufReader::new(&s).read_line(&mut line).unwrap();
                    let t = line.trim();
                    reqs.push(t.to_owned());
                    let reply = handler(t);
                    s.write_all(reply.as_bytes()).unwrap();
                    s.write_all(b"\n").unwrap();
                }
                reqs
            });
            (dir, path, h)
        }

        // Roadbed merges RoadbedWindowRects; stock Niri never queries it.
        let (_dr, sock_rb, hr) = serve("wm-rb-wins", 4, |req| match req {
            "\"Windows\"" => {
                r#"{"Ok":{"Windows":[{"id":42,"title":"main.rs","app_id":"kitty","pid":300,"workspace_id":10,"is_focused":true,"is_floating":false,"is_urgent":false,"layout":{"tile_pos_in_workspace_view":[0.0,36.0],"window_offset_in_tile":[0.0,4.0],"window_size":[960.0,1000.0]}},{"id":43,"title":"Chat","app_id":"Slack","pid":301,"workspace_id":10,"is_focused":false,"is_floating":true,"is_urgent":false,"layout":{"tile_pos_in_workspace_view":null,"window_size":[800.0,600.0]}}]}}"#
            }
            "\"Workspaces\"" => {
                r#"{"Ok":{"Workspaces":[{"id":10,"idx":1,"name":"code","output":"DP-2","is_active":true,"is_focused":true,"is_urgent":false}]}}"#
            }
            "\"Outputs\"" => {
                r#"{"Ok":{"Outputs":{"DP-2":{"name":"DP-2","logical":{"x":2560,"y":0,"width":2560,"height":1440,"scale":1.0}}}}}"#
            }
            "\"RoadbedWindowRects\"" => {
                r#"{"Ok":{"RoadbedWindowRects":[{"window_id":43,"app_id":"Slack","title":"Chat","output":"DP-2","x":2800.0,"y":150.0,"width":800.0,"height":600.0,"floating":true,"redaction":"none"}]}}"#
            }
            _ => r#"{"Err":"unexpected"}"#,
        });
        let rb_wins = windows_at(&sock_rb, Compositor::Roadbed).unwrap();
        let slack = rb_wins.iter().find(|w| w.id == "43").unwrap();
        assert!(slack.has_geometry);
        assert_eq!(
            (slack.x, slack.y, slack.width, slack.height),
            (2800.0, 150.0, 800.0, 600.0)
        );
        let rb_reqs = hr.join().unwrap();
        assert!(rb_reqs.contains(&"\"RoadbedWindowRects\"".to_owned()));

        // Roadbed degrades gracefully when RoadbedWindowRects errors.
        let (_df, sock_fb, hf) = serve("wm-rb-wins-err", 3, |req| match req {
            "\"Windows\"" => {
                r#"{"Ok":{"Windows":[{"id":43,"title":"Chat","app_id":"Slack","pid":301,"workspace_id":10,"is_focused":false,"is_floating":true,"is_urgent":false}]}}"#
            }
            "\"Workspaces\"" => {
                r#"{"Ok":{"Workspaces":[{"id":10,"idx":1,"name":"code","output":"DP-2","is_active":true,"is_focused":true,"is_urgent":false}]}}"#
            }
            "\"RoadbedWindowRects\"" => r#"{"Err":"not supported"}"#,
            _ => r#"{"Err":"unexpected"}"#,
        });
        let fb_wins = windows_at(&sock_fb, Compositor::Roadbed).unwrap();
        assert_eq!(fb_wins.len(), 1);
        assert!(!fb_wins[0].has_geometry);
        assert_eq!(hf.join().unwrap().len(), 3);

        // Stock Niri must never ask for RoadbedWindowRects.
        let (_dn, sock_n, hn) = serve("wm-niri-wins", 3, |req| match req {
            "\"Windows\"" => {
                r#"{"Ok":{"Windows":[{"id":42,"title":"main.rs","app_id":"kitty","pid":300,"workspace_id":10,"is_focused":true,"is_floating":false,"is_urgent":false,"layout":{"tile_pos_in_workspace_view":[0.0,36.0],"window_offset_in_tile":[0.0,4.0],"window_size":[960.0,1000.0]}}]}}"#
            }
            "\"Workspaces\"" => {
                r#"{"Ok":{"Workspaces":[{"id":10,"idx":1,"name":"code","output":"DP-1","is_active":true,"is_focused":true,"is_urgent":false}]}}"#
            }
            "\"Outputs\"" => {
                r#"{"Ok":{"Outputs":{"DP-1":{"name":"DP-1","logical":{"x":100,"y":0,"width":1920,"height":1080,"scale":1.0}}}}}"#
            }
            _ => r#"{"Err":"unexpected"}"#,
        });
        let n_wins = windows_at(&sock_n, Compositor::Niri).unwrap();
        assert_eq!(n_wins.len(), 1);
        assert!(n_wins[0].has_geometry);
        assert!(
            !hn.join()
                .unwrap()
                .contains(&"\"RoadbedWindowRects\"".to_owned())
        );

        // Roadbed session_locked and honors_activation: true, false, and Err->Unsupported.
        let (_ds, sock_st, hs) = serve("wm-rb-status", 4, |req| match req {
            "\"RoadbedInfo\"" => {
                static CALL: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                match CALL.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                    0 | 1 => {
                        r#"{"Ok":{"RoadbedInfo":{"version":"0.2.0","base_niri":"26.12","shell_socket":null,"siding_workspace":"siding","active_profile":"desk","active_drawer":null,"trust_active":false,"blocked_focus_steals":0,"locked":true,"honors_activation":false,"cursor_x":0.0,"cursor_y":0.0}}}"#
                    }
                    _ => r#"{"Err":"unknown variant"}"#,
                }
            }
            _ => r#"{"Err":"unexpected"}"#,
        });
        assert!(session_locked_at(Compositor::Roadbed, &sock_st).unwrap());
        assert!(!honors_activation_at(Compositor::Roadbed, &sock_st).unwrap());
        assert!(
            session_locked_at(Compositor::Roadbed, &sock_st)
                .unwrap_err()
                .is_unsupported()
        );
        assert!(
            honors_activation_at(Compositor::Roadbed, &sock_st)
                .unwrap_err()
                .is_unsupported()
        );
        hs.join().unwrap();
        assert!(
            session_locked_at(Compositor::Niri, &sock_st)
                .unwrap_err()
                .is_unsupported()
        );
        assert!(
            honors_activation_at(Compositor::Niri, &sock_st)
                .unwrap_err()
                .is_unsupported()
        );
    }
}
