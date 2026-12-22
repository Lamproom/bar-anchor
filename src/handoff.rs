//! Exact click-rectangle handoff from a bar host (such as Gantry) to drawers.
//!
//! Waybar does not tell apps where their clicked module sits, so drawers fall
//! back to asking the compositor for the cursor position or guessing from a
//! [`BarHint`](crate::BarHint). A bar host that knows the exact widget bounds
//! writes the monitor-local logical [`Anchor`] here right before launching the
//! app's click action:
//!
//! 1. `BAR_ANCHOR_JSON` in the child's environment (preferred when spawning a
//!    command directly), and
//! 2. `$BAR_ANCHOR_RUNTIME_DIR/bar-click.json` (or
//!    `$XDG_RUNTIME_DIR/bar-anchor/bar-click.json`) with a short TTL so an
//!    already-running daemon invoked over IPC still receives the exact rect.

use crate::Anchor;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Environment variable carrying a serialized [`Anchor`] JSON object.
pub const ENV_ANCHOR: &str = "BAR_ANCHOR_JSON";
/// Environment variable naming the launching bar's layer-shell namespace.
pub const ENV_BAR: &str = "BAR_ANCHOR_BAR";
/// Maximum age of a click handoff file before it is treated as stale.
pub const CLICK_TTL_MS: u64 = 1500;
/// Layer-shell namespace used by Gantry, accepted alongside `waybar`.
pub const GANTRY_BAR: &str = "gantry";

#[cfg(any(unix, test))]
const CLICK_FILE: &str = "bar-click.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct ClickRecord {
    ts_ms: u64,
    bar: String,
    anchor: Anchor,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(unix)]
fn click_dir() -> Option<PathBuf> {
    if let Some(dir) = crate::runtime_override() {
        return Some(dir);
    }
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("bar-anchor"))
}

#[cfg(unix)]
fn click_path() -> Option<PathBuf> {
    click_dir().map(|d| d.join(CLICK_FILE))
}

#[cfg(not(unix))]
fn click_path() -> Option<PathBuf> {
    None
}

/// Atomically writes `anchor` and `bar_namespace` to `bar-click.json`.
pub fn write_click(anchor: &Anchor, bar_namespace: &str) -> Result<()> {
    let path = click_path().context("no runtime directory for bar-anchor handoff")?;
    write_click_at(&path, anchor, bar_namespace, now_ms())
}

fn write_click_at(path: &Path, anchor: &Anchor, bar_namespace: &str, ts_ms: u64) -> Result<()> {
    let parent = path.parent().context("handoff path has no parent")?;
    std::fs::create_dir_all(parent)?;
    let rec = ClickRecord {
        ts_ms,
        bar: bar_namespace.to_owned(),
        anchor: anchor.clone(),
    };
    let bytes = serde_json::to_vec(&rec)?;
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Reads an exact handoff [`Anchor`] from `BAR_ANCHOR_JSON` or a fresh
/// `bar-click.json`. When `center` is true, returns the anchor with
/// `center = true`.
pub fn read_click(center: bool) -> Option<Anchor> {
    if let Ok(raw) = std::env::var(ENV_ANCHOR)
        && let Some(a) = parse_anchor_env(&raw, center)
    {
        return Some(a);
    }
    let path = click_path()?;
    read_click_at(&path, now_ms(), CLICK_TTL_MS, center)
}

fn parse_anchor_env(raw: &str, center: bool) -> Option<Anchor> {
    let mut a: Anchor = serde_json::from_str(raw.trim()).ok()?;
    if center {
        a.center = true;
    }
    Some(a)
}

fn read_click_at(path: &Path, now_ms: u64, ttl_ms: u64, center: bool) -> Option<Anchor> {
    let raw = std::fs::read(path).ok()?;
    let mut rec: ClickRecord = serde_json::from_slice(&raw).ok()?;
    if now_ms.saturating_sub(rec.ts_ms) > ttl_ms || rec.ts_ms > now_ms.saturating_add(ttl_ms) {
        return None;
    }
    if center {
        rec.anchor.center = true;
    }
    Some(rec.anchor)
}

/// Returns the active bar's layer-shell namespace: `BAR_ANCHOR_BAR` if set,
/// else a fresh `bar-click.json`'s `bar` field, else `default_ns`.
pub fn active_bar_namespace(default_ns: &str) -> String {
    if let Ok(ns) = std::env::var(ENV_BAR) {
        let trimmed = ns.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    if let Some(path) = click_path()
        && let Some(ns) = read_bar_at(&path, now_ms(), CLICK_TTL_MS)
    {
        return ns;
    }
    default_ns.to_owned()
}

fn read_bar_at(path: &Path, now_ms: u64, ttl_ms: u64) -> Option<String> {
    let raw = std::fs::read(path).ok()?;
    let rec: ClickRecord = serde_json::from_slice(&raw).ok()?;
    if now_ms.saturating_sub(rec.ts_ms) > ttl_ms || rec.ts_ms > now_ms.saturating_add(ttl_ms) {
        return None;
    }
    (!rec.bar.is_empty()).then_some(rec.bar)
}

/// Whether a layer surface namespace belongs to the bar. When looking for the
/// default `waybar` bar, Gantry's `gantry` surface also matches so drawers
/// built before switching continue recognizing the bar without changes.
#[cfg(any(test, all(target_os = "linux", feature = "gtk")))]
pub(crate) fn matches_bar_namespace(candidate: &str, configured: &str) -> bool {
    candidate == configured || (configured == "waybar" && candidate == GANTRY_BAR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Edge;

    fn sample_anchor() -> Anchor {
        Anchor {
            monitor: Some("DP-3".into()),
            edge: Edge::Bottom,
            x: 1842.5,
            y: 1417.0,
            width: 2560.0,
            height: 1440.0,
            reserved: [0.0, 0.0, 0.0, 40.0],
            center: false,
            physical: false,
            inset: 6.0,
        }
    }

    fn temp_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("bar-anchor-handoff-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(CLICK_FILE)
    }

    #[test]
    fn env_anchor_parses_and_respects_center_override() {
        let a = sample_anchor();
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(parse_anchor_env(&json, false), Some(a.clone()));
        let centered = parse_anchor_env(&json, true).unwrap();
        assert!(centered.center);
        assert_eq!(centered.x, a.x);
        assert_eq!(parse_anchor_env("not json", false), None);
    }

    #[test]
    fn file_round_trip_and_ttl_expiry() {
        let path = temp_path("round-trip");
        let a = sample_anchor();
        write_click_at(&path, &a, "gantry", 10_000).unwrap();

        assert_eq!(
            read_click_at(&path, 10_500, CLICK_TTL_MS, false),
            Some(a.clone())
        );
        assert_eq!(
            read_bar_at(&path, 10_500, CLICK_TTL_MS).as_deref(),
            Some("gantry")
        );
        assert!(
            read_click_at(&path, 11_500, CLICK_TTL_MS, true)
                .unwrap()
                .center
        );

        // Expired past TTL.
        assert_eq!(read_click_at(&path, 12_000, CLICK_TTL_MS, false), None);
        assert_eq!(read_bar_at(&path, 12_000, CLICK_TTL_MS), None);

        // Clock far behind record is also ignored.
        assert_eq!(read_click_at(&path, 5_000, CLICK_TTL_MS, false), None);

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn matches_waybar_and_gantry_namespaces() {
        assert!(matches_bar_namespace("waybar", "waybar"));
        assert!(matches_bar_namespace("gantry", "waybar"));
        assert!(matches_bar_namespace("gantry", "gantry"));
        assert!(!matches_bar_namespace("waybar", "gantry"));
        assert!(!matches_bar_namespace("notifications", "waybar"));
        assert!(!matches_bar_namespace("gantry", "my-custom-bar"));
    }
}
