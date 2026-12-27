//! Asks Hyprland where the bar is and where the click happened, by talking to
//! its IPC socket directly (no `hyprctl` processes).
//!
//! New callers that want monitors, windows, workspaces, binds, actions,
//! screencasting or lock state should prefer the typed compositor-agnostic
//! functions in [`crate::wm`] (also re-exported at the crate root).

use crate::{Anchor, Edge};
use anyhow::{Result, anyhow};
use serde::Deserialize;
use std::collections::BTreeMap;
#[cfg(unix)]
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Where Hyprland keeps one directory per running instance (`$XDG_RUNTIME_DIR/hypr`).
pub fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(|rt| PathBuf::from(rt).join("hypr"))
}

/// The instance signature directory name owning `socket`.
pub fn instance(socket: &Path) -> Option<String> {
    let name = socket.parent()?.file_name()?.to_string_lossy();
    (!name.is_empty()).then(|| name.into_owned())
}

/// Where Hyprland's Lua config lives (`$XDG_CONFIG_HOME/hypr` or `~/.config/hypr`).
pub fn config_dir() -> Option<PathBuf> {
    if let Some(cfg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(cfg).join("hypr"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|h| PathBuf::from(h).join(".config").join("hypr"))
}

/// Strict `HYPRLAND_INSTANCE_SIGNATURE` lookup without scanning other instances.
pub(crate) fn env_socket() -> Option<PathBuf> {
    env_candidates(".socket.sock")
        .into_iter()
        .find(|p| p.exists())
}

fn env_candidates(filename: &str) -> Vec<PathBuf> {
    let Some(sig) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|v| !v.is_empty())
    else {
        return vec![];
    };
    let mut out = vec![];
    if let Some(dir) = runtime_dir() {
        out.push(dir.join(&sig).join(filename));
    }
    out.push(PathBuf::from("/tmp/hypr").join(sig).join(filename));
    out
}

fn discover_in(hypr_root: &Path, filename: &str) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(hypr_root) else {
        return vec![];
    };
    let mut found: Vec<_> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path().join(filename);
            let t = std::fs::metadata(&p).and_then(|m| m.modified()).ok()?;
            Some((t, p))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|(_, p)| p).collect()
}

fn order_by_display(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let ours = std::env::var("WAYLAND_DISPLAY").ok();
    let ours_name = ours
        .as_deref()
        .map(|d| d.rsplit('/').next().unwrap_or(d))
        .filter(|d| !d.is_empty());
    paths.sort_by_key(|p| matches!((ours_name, display(p)), (Some(o), Some(d)) if o != d));
    paths
}

fn candidate_sockets(filename: &str) -> Vec<PathBuf> {
    let mut out = env_candidates(filename);
    if let Some(dir) = runtime_dir() {
        out.extend(discover_in(&dir, filename));
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|p| p.exists() && seen.insert(p.clone()));
    order_by_display(out)
}

/// Candidate Hyprland command sockets (`.socket.sock`), preferring the
/// current `HYPRLAND_INSTANCE_SIGNATURE` and falling back to live instances
/// under `$XDG_RUNTIME_DIR/hypr/*` ordered newest first.
pub fn sockets() -> Vec<PathBuf> {
    candidate_sockets(".socket.sock")
}

/// Candidate Hyprland event sockets (`.socket2.sock`), preferring the current
/// `HYPRLAND_INSTANCE_SIGNATURE` and falling back to instances under
/// `$XDG_RUNTIME_DIR/hypr/*` ordered newest first.
pub fn event_sockets() -> Vec<PathBuf> {
    candidate_sockets(".socket2.sock")
}

/// Returns the first live Hyprland command socket, falling back to
/// `$XDG_RUNTIME_DIR/hypr/*` when a daemon has a stale or missing
/// `HYPRLAND_INSTANCE_SIGNATURE`.
pub fn socket() -> Option<PathBuf> {
    #[cfg(unix)]
    {
        sockets().into_iter().find(|p| crate::ipc::answers(p))
    }
    #[cfg(not(unix))]
    {
        sockets().into_iter().next()
    }
}

/// Returns the first live Hyprland event socket (`.socket2.sock`), falling
/// back to `$XDG_RUNTIME_DIR/hypr/*` when a daemon has a stale or missing
/// `HYPRLAND_INSTANCE_SIGNATURE`.
pub fn event_socket() -> Option<PathBuf> {
    #[cfg(unix)]
    {
        event_sockets().into_iter().find(|p| {
            let cmd = p.with_file_name(".socket.sock");
            if cmd.exists() {
                crate::ipc::answers(&cmd)
            } else {
                crate::ipc::answers(p)
            }
        })
    }
    #[cfg(not(unix))]
    {
        event_sockets().into_iter().next()
    }
}

/// Fallback directory scan for live Hyprland command sockets, used after
/// env-configured compositor candidates have been tried.
pub(crate) fn discovered_live_socket() -> Option<PathBuf> {
    #[cfg(unix)]
    {
        let dir = runtime_dir()?;
        order_by_display(discover_in(&dir, ".socket.sock"))
            .into_iter()
            .find(|p| crate::ipc::answers(p))
    }
    #[cfg(not(unix))]
    {
        None
    }
}

#[cfg(not(unix))]
pub fn query(_cmd: &str) -> Result<String> {
    Err(anyhow!("Hyprland only runs on Linux"))
}

/// Sends one command and returns the reply, in at most 800 ms.
#[cfg(unix)]
pub fn query(cmd: &str) -> Result<String> {
    let path = socket().ok_or_else(|| anyhow!("not running under Hyprland"))?;
    query_at(&path, cmd)
}

#[cfg(unix)]
pub(crate) fn query_at(path: &Path, cmd: &str) -> Result<String> {
    let mut s = crate::ipc::Timed::connect(path, crate::ipc::TIMEOUT)?;
    s.write_all(cmd.as_bytes())?;
    read_reply(s)
}

#[cfg(unix)]
fn read_reply(s: crate::ipc::Timed) -> Result<String> {
    let mut out = String::new();
    s.take(crate::ipc::MAX_REPLY).read_to_string(&mut out)?;
    Ok(out)
}

/// Sends a Hyprland dispatcher expression over the live socket and verifies
/// that Hyprland replies `ok`.
pub fn dispatch(expr: &str) -> crate::wm::Result<()> {
    #[cfg(unix)]
    {
        let path = socket().ok_or(crate::wm::Error::NoCompositor)?;
        dispatch_at(&path, expr)
    }
    #[cfg(not(unix))]
    {
        let _ = expr;
        Err(crate::wm::Error::NoCompositor)
    }
}

#[cfg(unix)]
pub(crate) fn dispatch_at(path: &Path, expr: &str) -> crate::wm::Result<()> {
    let reply = query_at(path, &format!("dispatch {expr}"))
        .map_err(|e| crate::wm::Error::Ipc(format!("Hyprland dispatch: {e:#}")))?;
    let trimmed = reply.trim();
    if trimmed.is_empty() || trimmed == "ok" {
        Ok(())
    } else {
        Err(crate::wm::Error::Ipc(format!("Hyprland: {trimmed}")))
    }
}

/// Tries a Hyprland 0.55+ Lua dispatcher expression first, falling back to
/// the legacy dispatcher syntax if Hyprland rejects the Lua form.
#[cfg(unix)]
pub(crate) fn dispatch_with_fallback_at(
    path: &Path,
    lua_expr: &str,
    legacy_cmd: &str,
) -> crate::wm::Result<()> {
    let first = query_at(path, &format!("dispatch {lua_expr}"))
        .map_err(|e| crate::wm::Error::Ipc(format!("Hyprland dispatch: {e:#}")))?;
    if first.trim() == "ok" {
        return Ok(());
    }
    let second = query_at(path, &format!("dispatch {legacy_cmd}"))
        .map_err(|e| crate::wm::Error::Ipc(format!("Hyprland dispatch: {e:#}")))?;
    let trimmed = second.trim();
    if trimmed == "ok" {
        Ok(())
    } else {
        Err(crate::wm::Error::Ipc(format!("Hyprland: {trimmed}")))
    }
}

/// Ends the Hyprland session. Hyprland may be gone before it replies, which
/// is no reason to try the legacy form.
#[cfg(unix)]
pub(crate) fn exit_at(path: &Path) -> crate::wm::Result<()> {
    let mut refused = String::new();
    for cmd in ["dispatch hl.dsp.exit()", "dispatch exit"] {
        match crate::ipc::last_request(path, cmd.as_bytes(), read_reply) {
            Ok(None) => return Ok(()),
            Ok(Some(reply)) if matches!(reply.trim(), "" | "ok") => return Ok(()),
            Ok(Some(reply)) => refused = reply.trim().to_owned(),
            Err(e) => return Err(crate::wm::Error::Ipc(format!("Hyprland exit: {e:#}"))),
        }
    }
    Err(crate::wm::Error::Ipc(format!("Hyprland: {refused}")))
}

/// Whether `addr` is a safe Hyprland hex window address (`0x...`).
pub fn valid_address(addr: &str) -> bool {
    addr.strip_prefix("0x")
        .is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Parses one line from Hyprland's `.socket2.sock` into a screencast event.
/// Ignores `screencastv2>>` and malformed lines.
pub fn parse_screencast_event(line: &str) -> Option<crate::wm::ScreencastEvent> {
    let rest = line.trim_end().strip_prefix("screencast>>")?;
    let (state, kind) = rest.split_once(',')?;
    let kind = kind.to_owned();
    match state.trim() {
        "1" => Some(crate::wm::ScreencastEvent::Started { kind }),
        "0" => Some(crate::wm::ScreencastEvent::Stopped { kind }),
        _ => None,
    }
}

/// Parses `j/getoption misc:focus_on_activate` JSON into a boolean.
pub fn parse_focus_on_activate(json: &str) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("bool")
        .and_then(serde_json::Value::as_bool)
        .or_else(|| {
            v.get("int")
                .and_then(serde_json::Value::as_i64)
                .map(|i| i != 0)
        })
}

/// Parses Hyprland's `j/locked` reply, reporting `Unsupported` when an older
/// Hyprland does not implement the query.
pub fn parse_locked(raw: &str) -> crate::wm::Result<bool> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("unknown request") {
        return Err(crate::wm::Error::Unsupported {
            compositor: crate::wm::Compositor::Hyprland,
            capability: "session lock query",
            detail: "this Hyprland version does not support j/locked",
        });
    }
    #[derive(Deserialize)]
    struct LockedReply {
        locked: bool,
    }
    let parsed: LockedReply = serde_json::from_str(trimmed)
        .map_err(|e| crate::wm::Error::Parse(format!("Hyprland j/locked: {e}")))?;
    Ok(parsed.locked)
}

/// Description to dispatcher expression, for every `hl.bind(...)` call in
/// `source` whose description is a string literal and whose dispatcher
/// uses no variables.
pub fn lua_binds(source: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut rest = source;
    while let Some(i) = rest.find("hl.bind(") {
        let after = &rest[i + "hl.bind(".len()..];
        // Skip commented-out lines.
        let line_start = rest[..i].rfind('\n').map_or(0, |n| n + 1);
        let commented = rest[line_start..i].contains("--");
        let Some((args, used)) = call_args(after) else {
            break;
        };
        rest = &after[used..];
        if commented || args.len() < 3 {
            continue;
        }
        let (expr, opts) = (args[1].trim(), args[2].trim());
        let Some(desc) = table_string(opts, "description") else {
            continue;
        };
        if literal_dispatch(expr) {
            out.insert(desc, expr.to_string());
        }
    }
    out
}

/// [`lua_binds`] over every `.lua` file in `dir` (`~/.config/hypr`).
pub fn read_lua_binds(dir: &Path) -> BTreeMap<String, String> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "lua"))
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .flat_map(|src| lua_binds(&src))
        .collect()
}

/// Whether a dispatcher expression is `hl.dsp...(...)` over literals only:
/// strings, numbers, booleans and tables with named keys.
pub fn literal_dispatch(expr: &str) -> bool {
    if !expr.starts_with("hl.dsp.") {
        return false;
    }
    // Drop strings, then every identifier must be the hl.dsp chain, a table
    // key (followed by `=`) or a boolean.
    let mut bare = String::new();
    let mut quote: Option<char> = None;
    let mut esc = false;
    for c in expr.chars() {
        if let Some(q) = quote {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == q {
                quote = None;
                bare.push('S');
                bare.push(' ');
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
        } else {
            bare.push(c);
        }
    }
    if quote.is_some() || bare.contains("..") {
        return false;
    }
    let chain_end = bare.find('(').unwrap_or(bare.len());
    let (chain, rest) = bare.split_at(chain_end);
    if !chain
        .split('.')
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_'))
    {
        return false;
    }
    let cs: Vec<char> = rest.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i].is_alphabetic() || cs[i] == '_' {
            let start = i;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            let word: String = cs[start..i].iter().collect();
            let next = cs[i..].iter().find(|c| !c.is_whitespace());
            let is_key = next == Some(&'=');
            if !(is_key || word == "S" || word == "true" || word == "false") {
                return false;
            }
        } else {
            i += 1;
        }
    }
    true
}

fn call_args(s: &str) -> Option<(Vec<String>, usize)> {
    let mut depth = 0;
    let mut args = vec![];
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut esc = false;
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            cur.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            '(' | '{' | '[' => {
                depth += 1;
                cur.push(c);
            }
            ')' | '}' | ']' if depth > 0 => {
                depth -= 1;
                cur.push(c);
            }
            ')' => {
                args.push(cur);
                return Some((args, i + 1));
            }
            ',' if depth == 0 => args.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    None
}

fn table_string(table: &str, key: &str) -> Option<String> {
    let mut rest = table;
    while let Some(i) = rest.find(key) {
        let before_ok = rest[..i]
            .chars()
            .last()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        let after = rest[i + key.len()..].trim_start();
        if before_ok && let Some(v) = after.strip_prefix('=') {
            return lua_string(v.trim_start());
        }
        rest = &rest[i + key.len()..];
    }
    None
}

fn lua_string(s: &str) -> Option<String> {
    let q = s.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let mut out = String::new();
    let mut esc = false;
    for (i, c) in s.char_indices().skip(1) {
        if esc {
            out.push(match c {
                'n' => '\n',
                't' => '\t',
                c => c,
            });
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == q {
            let tail = s[i + 1..].trim_start();
            if tail.is_empty() || tail.starts_with(',') || tail.starts_with('}') {
                return Some(out);
            }
            return None;
        } else {
            out.push(c);
        }
    }
    None
}

/// The Wayland display the Hyprland at `socket` serves: the second line of
/// the lock file next to it.
pub(crate) fn display(socket: &std::path::Path) -> Option<String> {
    let lock = std::fs::read_to_string(socket.with_file_name("hyprland.lock")).ok()?;
    let name = lock.lines().nth(1)?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

#[derive(Debug, Clone, Deserialize)]
pub struct Monitor {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub transform: i64,
    #[serde(default)]
    pub reserved: Vec<f64>,
    #[serde(default)]
    pub focused: bool,
}

fn one() -> f64 {
    1.0
}

impl Monitor {
    /// Size in layout (logical) pixels.
    pub fn logical(&self) -> (f64, f64) {
        let s = if self.scale > 0.0 { self.scale } else { 1.0 };
        let (w, h) = unscaled(self.width, self.height, s);
        if self.transform % 2 == 1 {
            (h, w)
        } else {
            (w, h)
        }
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        let (w, h) = self.logical();
        x >= self.x && x < self.x + w && y >= self.y && y < self.y + h
    }
}

/// A mode's size in layout pixels. Hyprland only takes scales in 120ths that
/// leave whole pixels, but up to 0.56 it printed them with two decimals:
/// 1.33 for 160/120. The scale it meant is the 120th nearby that comes out
/// whole.
fn unscaled(w: f64, h: f64, scale: f64) -> (f64, f64) {
    let off = |s: f64| {
        let (w, h) = (w / s, h / s);
        (w - w.round()).abs().max((h - h.round()).abs())
    };
    let near = |s: f64| off(s) < 0.02;
    let meant = if near(scale) {
        Some(scale)
    } else {
        // Two candidates at most, since the rounding is under 0.6 of a step.
        let k = (scale * 120.0).round();
        [k - 1.0, k, k + 1.0]
            .into_iter()
            .map(|k| k / 120.0)
            .filter(|s| *s > 0.0 && (s - scale).abs() < 0.0051 && near(*s))
            .min_by(|a, b| off(*a).total_cmp(&off(*b)))
    };
    match meant {
        Some(s) => ((w / s).round(), (h / s).round()),
        None => (w / scale, h / scale),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Layer {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub namespace: String,
    /// The process the surface belongs to.
    #[serde(default)]
    pub pid: Option<i64>,
}

impl Layer {
    /// Whether a point in layout coordinates is on the surface.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// How far a point is from the surface; 0 on it.
    fn distance(&self, x: f64, y: f64) -> f64 {
        let dx = (self.x - x).max(x - (self.x + self.w)).max(0.0);
        let dy = (self.y - y).max(y - (self.y + self.h)).max(0.0);
        dx.hypot(dy)
    }
}

#[derive(Debug, Clone, Deserialize)]
struct MonitorLayers {
    levels: BTreeMap<String, Vec<Layer>>,
}

#[derive(Debug, Clone, Deserialize)]
struct CursorPos {
    x: f64,
    y: f64,
}

/// Every layer surface, with the level it is on ("0" background to "3"
/// overlay).
pub fn layers() -> Result<Vec<(String, Layer)>> {
    parse_layers(&query("j/layers")?)
}

pub(crate) fn parse_layers(json: &str) -> Result<Vec<(String, Layer)>> {
    let all: BTreeMap<String, MonitorLayers> = serde_json::from_str(json)?;
    Ok(all
        .into_values()
        .flat_map(|m| m.levels)
        .flat_map(|(level, ls)| ls.into_iter().map(move |l| (level.clone(), l)))
        .collect())
}

/// Works out the anchor from raw IPC replies. Split out so it can be tested
/// against recorded output. `bar_namespace` is the bar's layer-shell
/// namespace; with several such bars on the monitor, the one nearest the
/// cursor counts.
pub fn compute_anchor(
    cursor_json: &str,
    monitors_json: &str,
    layers_json: &str,
    bar_namespace: &str,
    center: bool,
) -> Result<Anchor> {
    let monitors: Vec<Monitor> = serde_json::from_str(monitors_json)?;
    let cursor: Option<CursorPos> = serde_json::from_str(cursor_json).ok();
    let mon = match &cursor {
        Some(c) => {
            let at = || monitors.iter().filter(|m| m.contains(c.x, c.y));
            at().find(|m| m.focused).or_else(|| at().next())
        }
        None => None,
    }
    .or_else(|| monitors.iter().find(|m| m.focused))
    .or_else(|| monitors.first())
    .ok_or_else(|| anyhow!("no monitors"))?;
    let (w, h) = mon.logical();
    let mut reserved = [0.0; 4];
    for (i, r) in mon.reserved.iter().take(4).enumerate() {
        reserved[i] = *r;
    }
    let (cx, cy) = match &cursor {
        Some(c) => (c.x - mon.x, c.y - mon.y),
        None => (w / 2.0, h / 2.0),
    };

    let layers: BTreeMap<String, MonitorLayers> =
        serde_json::from_str(layers_json).unwrap_or_default();
    let bar = layers.get(&mon.name).and_then(|ml| {
        let find = |ns: &str| {
            ml.levels
                .values()
                .flatten()
                .filter(|l| l.namespace == ns)
                // The first of equals, so no cursor means the first bar.
                .min_by(|a, b| {
                    let d = |l: &Layer| cursor.as_ref().map_or(0.0, |c| l.distance(c.x, c.y));
                    d(a).total_cmp(&d(b))
                })
                .cloned()
        };
        find(bar_namespace).or_else(|| {
            (bar_namespace == "waybar")
                .then(|| find(crate::handoff::GANTRY_BAR))
                .flatten()
        })
    });
    let mut inset = 0.0;
    let edge = match bar {
        Some(b) => {
            let (bx, by) = (b.x - mon.x, b.y - mon.y);
            let (edge, depth, side) = if b.w >= b.h {
                if by + b.h / 2.0 < h / 2.0 {
                    (Edge::Top, by + b.h, 1)
                } else {
                    (Edge::Bottom, h - by, 3)
                }
            } else if bx + b.w / 2.0 < w / 2.0 {
                (Edge::Left, bx + b.w, 0)
            } else {
                (Edge::Right, w - bx, 2)
            };
            // What the bar covers without reserving it (`exclusive: false`).
            inset = (depth - reserved[side]).max(0.0);
            edge
        }
        None => {
            // No bar found: the side with the largest reserved space.
            crate::widest(&reserved).unwrap_or(Edge::Bottom)
        }
    };
    Ok(Anchor {
        monitor: Some(mon.name.clone()),
        edge,
        x: cx,
        y: cy,
        width: w,
        height: h,
        reserved,
        center,
        physical: false,
        inset,
    })
}

/// Queries Hyprland for the current anchor. `None` outside Hyprland.
/// `bar_namespace` is the bar's layer-shell namespace (`waybar`), not the
/// drawer's. Prefer [`crate::anchor`] for compositor-agnostic anchoring.
pub fn anchor(bar_namespace: &str, center: bool) -> Option<Anchor> {
    anchor_at(&socket()?, bar_namespace, center)
}

#[cfg(unix)]
pub(crate) fn anchor_at(socket: &Path, bar_namespace: &str, center: bool) -> Option<Anchor> {
    let cursor = if center {
        String::new()
    } else {
        query_at(socket, "j/cursorpos").unwrap_or_default()
    };
    let monitors = query_at(socket, "j/monitors").ok()?;
    let layers = query_at(socket, "j/layers").unwrap_or_default();
    compute_anchor(&cursor, &monitors, &layers, bar_namespace, center).ok()
}

#[cfg(not(unix))]
pub(crate) fn anchor_at(_socket: &Path, _bar_namespace: &str, _center: bool) -> Option<Anchor> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITORS: &str = r#"[
      {"name":"DP-3","x":0,"y":0,"width":2560,"height":1440,"scale":1.0,"transform":0,"reserved":[0,0,0,24],"focused":false},
      {"name":"DP-2","x":2560,"y":0,"width":2560,"height":1440,"scale":1.0,"transform":0,"reserved":[0,0,0,24],"focused":true}
    ]"#;
    const LAYERS: &str = r#"{
      "DP-2":{"levels":{"0":[],"2":[{"address":"0x1","x":2560,"y":1416,"w":2560,"h":24,"namespace":"waybar","pid":1}]}},
      "DP-3":{"levels":{"2":[{"address":"0x2","x":0,"y":1416,"w":2560,"h":24,"namespace":"waybar","pid":1}]}}
    }"#;

    #[test]
    fn bottom_bar_click() {
        let a =
            compute_anchor(r#"{"x":4870,"y":1428}"#, MONITORS, LAYERS, "waybar", false).unwrap();
        assert_eq!(a.monitor.as_deref(), Some("DP-2"));
        assert_eq!(a.edge, Edge::Bottom);
        assert_eq!(a.x, 2310.0);
        assert_eq!(a.reserved, [0.0, 0.0, 0.0, 24.0]);
        assert_eq!(a.width, 2560.0);
    }

    #[test]
    fn top_and_side_bars() {
        let top =
            r#"{"DP-3":{"levels":{"2":[{"x":0,"y":0,"w":2560,"h":30,"namespace":"waybar"}]}}}"#;
        let a = compute_anchor(r#"{"x":100,"y":10}"#, MONITORS, top, "waybar", false).unwrap();
        assert_eq!(a.edge, Edge::Top);
        let left =
            r#"{"DP-3":{"levels":{"2":[{"x":0,"y":0,"w":40,"h":1440,"namespace":"waybar"}]}}}"#;
        let a = compute_anchor(r#"{"x":10,"y":700}"#, MONITORS, left, "waybar", false).unwrap();
        assert_eq!(a.edge, Edge::Left);
    }

    #[test]
    fn no_bar_falls_back_to_reserved() {
        let a = compute_anchor(r#"{"x":10,"y":10}"#, MONITORS, "{}", "waybar", false).unwrap();
        assert_eq!(a.edge, Edge::Bottom);
        let a = compute_anchor("", MONITORS, LAYERS, "waybar", true).unwrap();
        assert_eq!(a.monitor.as_deref(), Some("DP-2"));
        assert!(a.center);
    }

    #[test]
    fn scaled_monitor() {
        let m = r#"[{"name":"eDP-1","x":0,"y":0,"width":2880,"height":1800,"scale":2.0,"reserved":[0,32,0,0]}]"#;
        let a = compute_anchor(r#"{"x":700,"y":5}"#, m, "{}", "waybar", false).unwrap();
        assert_eq!(a.width, 1440.0);
        assert_eq!(a.edge, Edge::Top);
    }

    fn bars(layers: &str, cursor: (f64, f64)) -> Anchor {
        let cursor = format!(r#"{{"x":{},"y":{}}}"#, cursor.0, cursor.1);
        compute_anchor(&cursor, MONITORS, layers, "waybar", false).unwrap()
    }

    #[test]
    fn of_two_bars_the_clicked_one_counts() {
        let top = r#"{"x":0,"y":0,"w":2560,"h":30,"namespace":"waybar"}"#;
        let bottom = r#"{"x":0,"y":1400,"w":2560,"h":40,"namespace":"waybar"}"#;
        for (a, b) in [(top, bottom), (bottom, top)] {
            let l = format!(r#"{{"DP-3":{{"levels":{{"2":[{a},{b}]}}}}}}"#);
            assert_eq!(bars(&l, (2400.0, 1420.0)).edge, Edge::Bottom);
            assert_eq!(bars(&l, (100.0, 10.0)).edge, Edge::Top);
            // Off both: the nearest.
            assert_eq!(bars(&l, (100.0, 300.0)).edge, Edge::Top);
            assert_eq!(bars(&l, (100.0, 1100.0)).edge, Edge::Bottom);
        }
    }

    #[test]
    fn the_edge_goes_by_the_bar_s_middle() {
        let right =
            r#"{"DP-3":{"levels":{"2":[{"x":2520,"y":0,"w":40,"h":1440,"namespace":"waybar"}]}}}"#;
        assert_eq!(bars(right, (2530.0, 700.0)).edge, Edge::Right);
        // Other surfaces don't count, nor does a bar on another monitor.
        let dock = r#"{"DP-3":{"levels":{"2":[{"x":0,"y":0,"w":2560,"h":60,"namespace":"dock"}]}},
                       "DP-2":{"levels":{"2":[{"x":2560,"y":0,"w":2560,"h":30,"namespace":"waybar"}]}}}"#;
        assert_eq!(bars(dock, (100.0, 10.0)).edge, Edge::Bottom);
        // Tall enough to start above the middle.
        let deep =
            r#"{"DP-3":{"levels":{"2":[{"x":0,"y":700,"w":2560,"h":740,"namespace":"waybar"}]}}}"#;
        assert_eq!(bars(deep, (100.0, 1000.0)).edge, Edge::Bottom);
    }

    #[test]
    fn a_bar_reaching_past_its_reserved_space_is_inset() {
        // Reserved 24 at the bottom, see MONITORS.
        let l =
            r#"{"DP-3":{"levels":{"2":[{"x":0,"y":1400,"w":2560,"h":34,"namespace":"waybar"}]}}}"#;
        assert_eq!(bars(l, (100.0, 1410.0)).inset, 16.0);
        let l = r#"{"DP-3":{"levels":{"2":[{"x":0,"y":6,"w":2560,"h":34,"namespace":"waybar"}]}}}"#;
        assert_eq!(bars(l, (100.0, 10.0)).inset, 40.0);
        let l = r#"{"DP-3":{"levels":{"2":[{"x":4,"y":0,"w":36,"h":1440,"namespace":"waybar"}]}}}"#;
        assert_eq!(bars(l, (10.0, 700.0)).inset, 40.0);
        let l =
            r#"{"DP-3":{"levels":{"2":[{"x":2520,"y":0,"w":36,"h":1440,"namespace":"waybar"}]}}}"#;
        assert_eq!(bars(l, (2530.0, 700.0)).inset, 40.0);
        assert_eq!(bars(LAYERS, (100.0, 1430.0)).inset, 0.0);
    }

    fn monitor(json: &str) -> Monitor {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_rotated_monitor_swaps_its_sides() {
        let m = monitor(r#"{"name":"a","x":0,"y":0,"width":2560,"height":1440,"transform":1}"#);
        assert_eq!(m.logical(), (1440.0, 2560.0));
        let m = monitor(r#"{"name":"a","x":0,"y":0,"width":2560,"height":1440,"transform":2}"#);
        assert_eq!(m.logical(), (2560.0, 1440.0));
    }

    #[test]
    fn a_scale_printed_with_two_decimals() {
        for (w, h, printed, size) in [
            (2560, 1440, "1.33", (1920.0, 1080.0)),
            (3840, 2160, "1.33", (2880.0, 1620.0)),
            (3840, 2160, "1.07", (3600.0, 2025.0)),
            (3840, 2160, "1.67", (2304.0, 1296.0)),
            (2880, 1800, "1.5", (1920.0, 1200.0)),
            (2560, 1440, "1.33333337", (1920.0, 1080.0)),
        ] {
            let m = monitor(&format!(
                r#"{{"name":"a","x":0,"y":0,"width":{w},"height":{h},"scale":{printed}}}"#
            ));
            assert_eq!(m.logical(), size, "{w}x{h} at {printed}");
        }
        // Nothing nearby comes out whole: as printed.
        let m = monitor(r#"{"name":"a","x":0,"y":0,"width":1366,"height":768,"scale":1.21}"#);
        assert_eq!(m.logical(), (1366.0 / 1.21, 768.0 / 1.21));
    }

    #[test]
    fn the_monitor_next_to_a_scaled_one() {
        let m = r#"[{"name":"L","x":0,"y":0,"width":2560,"height":1440,"scale":1.33},
                    {"name":"R","x":1920,"y":0,"width":1920,"height":1080,"scale":1.0}]"#;
        let a = compute_anchor(r#"{"x":1921,"y":500}"#, m, "{}", "waybar", false).unwrap();
        assert_eq!(a.monitor.as_deref(), Some("R"));
        assert_eq!((a.x, a.y), (1.0, 500.0));
    }

    #[test]
    fn a_cursor_below_the_layout_s_origin() {
        let m =
            r#"[{"name":"up","x":-100,"y":-1080,"width":1920,"height":1080,"reserved":[7,0,0,0]}]"#;
        let a = compute_anchor(r#"{"x":-40,"y":-1000}"#, m, "{}", "waybar", false).unwrap();
        assert_eq!((a.x, a.y), (60.0, 80.0));
        assert_eq!(a.edge, Edge::Left);
    }

    #[test]
    fn layers_keep_their_level_and_process() {
        let all = parse_layers(LAYERS).unwrap();
        assert_eq!(all.len(), 2);
        assert!(
            all.iter()
                .all(|(level, l)| level == "2" && l.pid == Some(1))
        );
        let l = &all[0].1;
        assert!(l.contains(l.x, l.y) && l.contains(l.x + l.w - 1.0, l.y + l.h - 1.0));
        assert!(!l.contains(l.x + l.w, l.y) && !l.contains(l.x, l.y - 1.0));
        assert!(parse_layers("").is_err());
    }

    #[test]
    fn the_lock_file_names_the_display() {
        let d = crate::testing::Scratch::new("lock");
        let sock = d.join(".socket.sock");
        assert_eq!(display(&sock), None);
        std::fs::write(d.join("hyprland.lock"), "841\nwayland-1\n").unwrap();
        assert_eq!(display(&sock).as_deref(), Some("wayland-1"));
        assert_eq!(
            instance(Path::new("/run/user/1000/hypr/sig_1/.socket2.sock")).as_deref(),
            Some("sig_1")
        );
    }

    #[test]
    fn parses_lua_binds_screencast_locked_and_activation() {
        let lua = r#"
local mod = "SUPER"
hl.bind(mod .. " + P", hl.dsp.exec_cmd("shot"), { description = "Shot · capture" })
-- hl.bind(mod .. " + Z", hl.dsp.exec_cmd("old"), { description = "Old" })
hl.bind(mod .. " + X", hl.dsp.exec_cmd("a" .. b), { description = "Dynamic" })
"#;
        let binds = lua_binds(lua);
        assert_eq!(binds.len(), 1);
        assert_eq!(
            binds.get("Shot · capture").map(String::as_str),
            Some("hl.dsp.exec_cmd(\"shot\")")
        );
        assert!(literal_dispatch(
            "hl.dsp.window.move({ workspace = 2, follow = true })"
        ));
        assert!(!literal_dispatch("os.execute(\"id\")"));

        assert!(valid_address("0x563701b4f770"));
        assert!(!valid_address("0x11;os.execute('x')"));
        assert!(!valid_address("1234"));

        assert_eq!(
            parse_screencast_event("screencast>>1,monitor\n"),
            Some(crate::wm::ScreencastEvent::Started {
                kind: "monitor".into()
            })
        );
        assert_eq!(
            parse_screencast_event("screencast>>0,window"),
            Some(crate::wm::ScreencastEvent::Stopped {
                kind: "window".into()
            })
        );
        assert_eq!(parse_screencast_event("screencastv2>>1,monitor,DP-1"), None);
        assert_eq!(parse_screencast_event("activewindow>>kitty,x"), None);

        assert_eq!(
            parse_focus_on_activate(r#"{"option":"misc:focus_on_activate","bool":false}"#),
            Some(false)
        );
        assert_eq!(parse_focus_on_activate(r#"{"int":1}"#), Some(true));
        assert_eq!(parse_focus_on_activate("bad"), None);

        assert!(parse_locked(r#"{"locked":true}"#).unwrap());
        assert!(!parse_locked(r#"{"locked":false}"#).unwrap());
        assert!(
            parse_locked("unknown request")
                .unwrap_err()
                .is_unsupported()
        );
    }
}
