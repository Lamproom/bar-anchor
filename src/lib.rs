//! Opening a panel from the bar icon that was clicked.
//!
//! Waybar does not publish where its modules are, so the panel asks the
//! compositor instead: where the cursor is, which monitor it is on, and which
//! edge the bar surface sits on. [`anchor`] does that for whichever
//! compositor runs: [`hypr`] knows the cursor, so the panel opens at the icon;
//! [`sway`] and [`niri`] know only the monitor, so the panel opens on that
//! monitor's bar where a [`BarHint`] from the bar's config says the icon is.
//! [`place`] turns the answer into a panel rectangle and a scale origin, so
//! the open animation grows out of the icon.
//!
//! [`drawers`] keeps one drawer open at a time across apps: opening one
//! tells the others to close.
//!
//! [`press`] reports mouse presses anywhere on screen without taking them.
//! With the `gtk` feature, `outside` builds on it: a click outside the
//! panel closes the drawer and still lands where it was aimed.
//!
//! [`screencast`] says whether the screen is shared or recorded.
//!
//! This crate started as Switchyard's anchoring code and keeps its [`Anchor`]
//! wire format.

#[cfg(all(target_os = "linux", feature = "gtk"))]
pub mod boot;
pub mod catalog;
pub mod clipboard;
pub mod config;
#[cfg(unix)]
pub mod control;
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub mod drawer;
#[cfg(unix)]
pub mod drawers;
#[cfg(unix)]
pub mod gantry;
pub mod handoff;
pub mod hypr;
#[cfg(unix)]
mod ipc;
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub mod keys;
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub mod kit;
#[cfg(unix)]
pub mod link;
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub mod look;
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub mod motion;
pub mod niri;
#[cfg(unix)]
mod niri_binds;
pub mod notify;
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub mod outside;
pub mod palette;
pub mod paste;
mod place;
#[cfg(unix)]
pub mod press;
pub mod roadbed;
pub mod screencast;
#[cfg(target_os = "linux")]
pub mod setup;
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub mod stage;
pub mod sway;
pub mod systemd;
#[cfg(test)]
mod testing;
#[cfg(all(target_os = "linux", any(feature = "clipboard", feature = "paste")))]
mod wayland;
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub mod widgets;
pub mod wm;

pub use place::{Rect, SIDE_MARGIN, place};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
pub use wm::{
    Bind, Compositor, Error as WmError, Monitor, OutputInfo, OutputMode, OutputTransform,
    ScreencastEvent, ScreencastStatus, Window, WindowTarget, Workspace, WorkspaceRef, WorkspaceTag,
    active_window, active_workspace, binds, close, compositor_kind, dispatch_bind, exit_session,
    focus, honors_activation, monitors, move_window, niri_like_socket, outputs, screencasting,
    session_locked, switch_workspace, windows, workspaces,
};

/// The screen edge the bar is on.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn as_str(self) -> &'static str {
        match self {
            Edge::Top => "top",
            Edge::Bottom => "bottom",
            Edge::Left => "left",
            Edge::Right => "right",
        }
    }
}

/// Where a panel should open, in monitor-local logical pixels.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Anchor {
    pub monitor: Option<String>,
    pub edge: Edge,
    /// Click position relative to the monitor's top-left corner.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Space other surfaces reserve: left, top, right, bottom.
    pub reserved: [f64; 4],
    /// Open centered on the monitor instead of at the click.
    pub center: bool,
    /// Coordinates are global physical pixels (tray icons) rather than
    /// monitor-local logical ones (Hyprland).
    #[serde(default)]
    pub physical: bool,
    /// How far the bar reaches past the space it reserves, for a bar that
    /// reserves less than it covers. Left out of the JSON when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub inset: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// What the caller knows about the bar from the bar's own config. Only sway
/// and niri need it: Hyprland reports the bar's surface and the cursor.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BarHint {
    /// The edge the bar is on.
    pub edge: Option<Edge>,
    /// The bar's thickness in logical pixels.
    pub size: Option<f64>,
    /// Where along the bar the icon sits: 0 at the left (or top) end, 0.5
    /// in the middle, 1 at the right (or bottom) end.
    pub along: Option<f64>,
}

/// The compositor whose IPC answers here: `Hyprland`, `niri` or `sway`.
///
/// A compositor started inside another inherits the outer one's variables,
/// so one that serves a different `WAYLAND_DISPLAY` than ours only counts
/// when no other answers.
pub fn compositor() -> Option<&'static str> {
    active_candidate().map(|c| c.name)
}

/// The first live compositor candidate, keeping env-configured sockets ahead
/// of fallback discovery.
pub(crate) fn active_candidate() -> Option<Candidate> {
    candidates().into_iter().find(|c| c.answers())
}

/// Whether this session looks like Hyprland's, without asking it.
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub(crate) fn expects_hyprland() -> bool {
    candidates().first().is_some_and(|c| c.name == HYPRLAND)
}

/// Whether this session looks like Roadbed's, without asking it.
#[cfg(all(target_os = "linux", feature = "gtk"))]
pub(crate) fn expects_roadbed() -> bool {
    candidates().first().is_some_and(|c| c.name == ROADBED)
}

const HYPRLAND: &str = "Hyprland";
const ROADBED: &str = "roadbed";
const NIRI: &str = "niri";
const SWAY: &str = "sway";

#[derive(Debug, Clone, PartialEq)]
struct Candidate {
    name: &'static str,
    socket: PathBuf,
    /// It serves another display than the one this process is on.
    elsewhere: bool,
}

impl Candidate {
    #[cfg(unix)]
    fn answers(&self) -> bool {
        ipc::answers(&self.socket)
    }

    #[cfg(not(unix))]
    fn answers(&self) -> bool {
        false
    }
}

/// The compositors with a socket here, the likeliest first.
///
/// Env-configured sockets always come before daemon-resilient Hyprland
/// directory discovery so a dead `HYPRLAND_INSTANCE_SIGNATURE` next to a live
/// `SWAYSOCK` or `NIRI_SOCKET` never bypasses the live env compositor.
fn candidates() -> Vec<Candidate> {
    let ours = std::env::var("WAYLAND_DISPLAY").ok();
    let hypr = hypr::env_socket().map(|s| (hypr::display(&s), s));
    let roadbed = roadbed::socket().map(|s| (roadbed::display(&s), s));
    let niri = niri::socket().map(|s| (niri::display(&s), s));
    let sway = sway::socket().map(|s| (None, s));
    let mut all = order(
        ours.as_deref(),
        [
            (HYPRLAND, hypr),
            (ROADBED, roadbed),
            (NIRI, niri),
            (SWAY, sway),
        ],
    );
    if let Some(live) = hypr::discovered_live_socket()
        && !all.iter().any(|c| c.socket == live)
    {
        let display = hypr::display(&live);
        let ours_name = ours
            .as_deref()
            .map(|d| d.rsplit('/').next().unwrap_or(d))
            .filter(|d| !d.is_empty());
        let elsewhere = matches!((ours_name, display.as_deref()), (Some(o), Some(d)) if o != d);
        all.push(Candidate {
            name: HYPRLAND,
            socket: live,
            elsewhere,
        });
    }
    all
}

type Found = Option<(Option<String>, PathBuf)>;

fn order(ours: Option<&str>, found: [(&'static str, Found); 4]) -> Vec<Candidate> {
    // It may be a path.
    let ours = ours
        .map(|d| d.rsplit('/').next().unwrap_or(d))
        .filter(|d| !d.is_empty());
    let mut all: Vec<_> = found
        .into_iter()
        .filter_map(|(name, f)| {
            let (display, socket) = f?;
            Some(Candidate {
                name,
                socket,
                elsewhere: matches!((ours, display), (Some(o), Some(d)) if o != d),
            })
        })
        .collect();
    all.sort_by_key(|c| c.elsewhere);
    all
}

/// Where the panel should open, from whichever compositor runs. `None` under
/// a compositor this crate cannot ask; the panel then opens centered.
///
/// `bar_namespace` is the bar's layer-shell namespace (`waybar` unless the
/// bar's config sets another), not the drawer's: Hyprland's layers are
/// searched for it to learn which edge the bar is on. On niri and sway, a
/// `hint` without a size or position gives way to a running Gantry's config.
pub fn anchor(bar_namespace: &str, hint: BarHint, center: bool) -> Option<Anchor> {
    if !center && let Some(a) = handoff::read_click(false) {
        return Some(a);
    }
    #[cfg(unix)]
    let hint = gantry::fill(hint);
    let all = candidates();
    let here = all.len() > 1
        && all.iter().any(|c| c.elsewhere)
        && all.iter().any(|c| !c.elsewhere && c.answers());
    all.iter()
        .filter(|c| !(here && c.elsewhere))
        .find_map(|c| match c.name {
            HYPRLAND => hypr::anchor_at(&c.socket, bar_namespace, center),
            ROADBED => roadbed::anchor_at(&c.socket, bar_namespace, hint, center)
                .or_else(|| niri::anchor_at(&c.socket, hint, center)),
            NIRI => niri::anchor_at(&c.socket, hint, center),
            _ => sway::anchor(hint, center),
        })
}

/// The side that reserves the most space, if any does.
pub(crate) fn widest(reserved: &[f64; 4]) -> Option<Edge> {
    let idx = (0..4).max_by(|a, b| reserved[*a].total_cmp(&reserved[*b]))?;
    (reserved[idx] > 0.0).then(|| [Edge::Left, Edge::Top, Edge::Right, Edge::Bottom][idx])
}

/// A point on the bar, in monitor-local pixels, standing in for the click:
/// `along` of the way down the bar's usable length (from the left or the
/// top), the middle when unknown, and across the bar's middle.
pub(crate) fn along_bar(
    edge: Edge,
    width: f64,
    height: f64,
    reserved: &[f64; 4],
    along: Option<f64>,
) -> (f64, f64) {
    let f = along.unwrap_or(0.5).clamp(0.0, 1.0);
    match edge {
        Edge::Top | Edge::Bottom => {
            let x = reserved[0] + (width - reserved[0] - reserved[2]) * f;
            let y = if edge == Edge::Top {
                reserved[1] / 2.0
            } else {
                height - reserved[3] / 2.0
            };
            (x, y)
        }
        Edge::Left | Edge::Right => {
            let y = reserved[1] + (height - reserved[1] - reserved[3]) * f;
            let x = if edge == Edge::Left {
                reserved[0] / 2.0
            } else {
                width - reserved[2] / 2.0
            };
            (x, y)
        }
    }
}

/// `BAR_ANCHOR_RUNTIME_DIR`: where a development build keeps what it shares
/// with other drawers, to leave the installed ones alone.
#[cfg(unix)]
fn runtime_override() -> Option<PathBuf> {
    std::env::var_os("BAR_ANCHOR_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_anchor_wire_format() {
        let json = r#"{"monitor":"DP-2","edge":"bottom","x":2310,"y":1428,"width":2560,"height":1440,"reserved":[0,0,0,24],"center":false}"#;
        let a: Anchor = serde_json::from_str(json).unwrap();
        assert_eq!(a.edge, Edge::Bottom);
        assert!(!a.physical);
        let back = serde_json::to_value(&a).unwrap();
        assert_eq!(back["edge"], "bottom");
        assert_eq!(back["reserved"][3], 24.0);
    }

    #[test]
    fn points_along_each_bar() {
        let r = [0.0, 0.0, 0.0, 30.0];
        assert_eq!(
            along_bar(Edge::Bottom, 1000.0, 800.0, &r, None),
            (500.0, 785.0)
        );
        assert_eq!(
            along_bar(Edge::Bottom, 1000.0, 800.0, &r, Some(0.0)),
            (0.0, 785.0)
        );
        let r = [0.0, 0.0, 40.0, 0.0];
        assert_eq!(
            along_bar(Edge::Right, 1000.0, 800.0, &r, Some(2.0)),
            (980.0, 800.0)
        );
        let r = [40.0, 24.0, 0.0, 0.0];
        assert_eq!(
            along_bar(Edge::Top, 1000.0, 800.0, &r, Some(1.0)),
            (1000.0, 12.0)
        );
    }

    /// Panels of other versions read this: names and shapes stay.
    #[test]
    fn writes_the_anchor_wire_format() {
        let a = Anchor {
            monitor: Some("DP-2".into()),
            edge: Edge::Left,
            x: 1.5,
            y: 2.0,
            width: 2560.0,
            height: 1440.0,
            reserved: [1.0, 2.0, 3.0, 4.0],
            center: true,
            physical: false,
            inset: 0.0,
        };
        let json = r#"{"monitor":"DP-2","edge":"left","x":1.5,"y":2.0,"width":2560.0,"height":1440.0,"reserved":[1.0,2.0,3.0,4.0],"center":true,"physical":false}"#;
        assert_eq!(serde_json::to_string(&a).unwrap(), json);
        assert_eq!(serde_json::from_str::<Anchor>(json).unwrap(), a);
        let a = Anchor { inset: 16.0, ..a };
        let json = serde_json::to_string(&a).unwrap();
        assert!(json.ends_with(r#","inset":16.0}"#), "{json}");
        assert_eq!(serde_json::from_str::<Anchor>(&json).unwrap(), a);
        for (edge, name) in [
            (Edge::Top, "top"),
            (Edge::Bottom, "bottom"),
            (Edge::Left, "left"),
            (Edge::Right, "right"),
        ] {
            assert_eq!(serde_json::to_value(edge).unwrap(), name);
            assert_eq!(edge.as_str(), name);
        }
    }

    #[test]
    fn the_widest_side() {
        assert_eq!(widest(&[0.0; 4]), None);
        for (i, e) in [Edge::Left, Edge::Top, Edge::Right, Edge::Bottom]
            .into_iter()
            .enumerate()
        {
            let mut r = [1.0; 4];
            r[i] = 2.0;
            assert_eq!(widest(&r), Some(e));
        }
    }

    #[test]
    fn a_nested_compositor_comes_first() {
        let at = |display: Option<&str>| Some((display.map(str::to_owned), PathBuf::from("s")));
        let names = |ours, hypr, niri, sway| {
            order(
                ours,
                [
                    (HYPRLAND, hypr),
                    (ROADBED, None),
                    (NIRI, niri),
                    (SWAY, sway),
                ],
            )
            .iter()
            .map(|c| c.name)
            .collect::<Vec<_>>()
        };
        let hypr = || at(Some("wayland-1"));
        let here = Some("wayland-1");
        assert_eq!(names(here, hypr(), None, None), [HYPRLAND]);
        assert_eq!(names(here, hypr(), None, at(None)), [HYPRLAND, SWAY]);
        let path = Some("/run/user/1000/wayland-1");
        assert_eq!(names(path, hypr(), None, at(None)), [HYPRLAND, SWAY]);
        // Inside another one, on its display.
        let inner = Some("wayland-2");
        assert_eq!(names(inner, hypr(), None, at(None)), [SWAY, HYPRLAND]);
        assert_eq!(
            names(inner, hypr(), at(Some("wayland-2")), None),
            [NIRI, HYPRLAND]
        );
        // Nothing to tell by, or nothing else to ask.
        assert_eq!(names(None, hypr(), None, at(None)), [HYPRLAND, SWAY]);
        assert_eq!(names(Some(""), hypr(), None, at(None)), [HYPRLAND, SWAY]);
        assert_eq!(names(inner, hypr(), None, None), [HYPRLAND]);
        assert!(names(here, None, None, None).is_empty());
        let both = order(
            Some("wayland-1"),
            [
                (HYPRLAND, None),
                (ROADBED, at(Some("wayland-1"))),
                (NIRI, at(Some("wayland-1"))),
                (SWAY, None),
            ],
        );
        assert_eq!(
            both.iter().map(|c| c.name).collect::<Vec<_>>(),
            [ROADBED, NIRI]
        );
    }
}
