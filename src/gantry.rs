//! Where Gantry's bar is, for compositors that cannot say.
//!
//! niri and sway report no layer surface geometry, and Gantry hands its exact
//! rectangle over only on a click. A drawer opened another way (a keybind, a
//! notification) reads the edge from Gantry's own config instead of taking
//! Waybar's default top.

use crate::{BarHint, Edge};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The keys of `gantry.toml` that place the bar, with Gantry's defaults.
#[derive(Deserialize)]
#[serde(default)]
struct Placement {
    position: Edge,
    height: f64,
    /// `[top, right, bottom, left]`.
    margins: [f64; 4],
    layout: Layout,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Layout {
    left: Vec<String>,
    center: Vec<String>,
    groups: BTreeMap<String, Vec<String>>,
}

impl Layout {
    /// How far along the bar `lamp` is. Gantry keeps every lamp on the right
    /// unless told otherwise.
    fn along(&self, lamp: &str) -> f64 {
        let holds = |part: &[String]| {
            part.iter().any(|e| {
                e == lamp
                    || e.strip_prefix("group:")
                        .and_then(|g| self.groups.get(g))
                        .is_some_and(|g| g.iter().any(|m| m == lamp))
            })
        };
        if holds(&self.left) {
            0.0
        } else if holds(&self.center) {
            0.5
        } else {
            1.0
        }
    }
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            position: Edge::Bottom,
            height: 38.0,
            margins: [0.0, 6.0, 6.0, 6.0],
            layout: Layout::default(),
        }
    }
}

fn parse(raw: &str, lamp: &str) -> BarHint {
    let p: Placement = toml::from_str(raw).unwrap_or_default();
    let gap = match p.position {
        Edge::Top => p.margins[0],
        _ => p.margins[2],
    };
    BarHint {
        edge: Some(p.position),
        size: Some(p.height + gap),
        along: Some(p.layout.along(lamp)),
    }
}

fn dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Whether Gantry is on screen: its control socket answers.
pub fn running() -> bool {
    dir("GANTRY_RUNTIME_DIR")
        .or_else(|| dir("XDG_RUNTIME_DIR").map(|d| d.join("gantry")))
        .is_some_and(|d| crate::ipc::answers(&d.join("gantry.sock")))
}

/// The lamp this program belongs to, by the name of its binary.
fn this_lamp() -> &'static str {
    let exe = std::env::current_exe().unwrap_or_default();
    let name = exe.file_stem().unwrap_or_default();
    crate::catalog::APPS
        .iter()
        .find(|s| name == s.binary || s.board_binary.is_some_and(|b| name == b))
        .map_or("", |s| s.id)
}

/// The running Gantry's hint, or `None` when Gantry is not the bar.
fn live() -> Option<BarHint> {
    if !running() {
        return None;
    }
    let config = dir("GANTRY_CONFIG_DIR").or_else(|| {
        dir("XDG_CONFIG_HOME")
            .or_else(|| dir("HOME").map(|h| h.join(".config")))
            .map(|d| d.join("gantry"))
    })?;
    let raw = std::fs::read_to_string(config.join("gantry.toml")).unwrap_or_default();
    Some(parse(&raw, this_lamp()))
}

/// `hint`, or Gantry's while it runs and the caller found no bar config. A
/// Waybar reader without a config still says "top", so an edge alone does not
/// count as knowing.
pub(crate) fn fill(hint: BarHint) -> BarHint {
    if hint.size.is_some() || hint.along.is_some() {
        return hint;
    }
    live().unwrap_or(hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_edge_and_falls_back_to_gantrys_defaults() {
        let bottom = parse("", "tannoy");
        assert_eq!((bottom.edge, bottom.size), (Some(Edge::Bottom), Some(44.0)));
        let top = parse(
            "theme = \"nord\"\nposition = \"top\"\nheight = 30\nmargins = [4, 0, 9, 0]\n",
            "",
        );
        assert_eq!((top.edge, top.size), (Some(Edge::Top), Some(34.0)));
        assert_eq!(parse("position = ", "").edge, Some(Edge::Bottom));
    }

    #[test]
    fn reads_where_the_lamp_is() {
        let raw = r#"
            [layout]
            left = ["workspaces", "group:media"]
            center = ["timetable"]
            [layout.groups]
            media = ["tannoy", "points"]
        "#;
        let along = |lamp| parse(raw, lamp).along;
        assert_eq!(along("tannoy"), Some(0.0));
        assert_eq!(along("timetable"), Some(0.5));
        assert_eq!(along("waybill"), Some(1.0));
    }

    #[test]
    fn a_known_bar_config_wins() {
        let known = BarHint {
            edge: Some(Edge::Top),
            size: Some(28.0),
            along: None,
        };
        assert_eq!(fill(known), known);
    }
}
