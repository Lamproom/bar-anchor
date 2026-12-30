//! Where Gantry's bar is, for compositors that cannot say.
//!
//! niri and sway report no layer surface geometry, and Gantry hands its exact
//! rectangle over only on a click. A drawer opened another way (a keybind, a
//! notification) reads the edge from Gantry's own config instead of taking
//! Waybar's default top.

use crate::{BarHint, Edge};
use serde::Deserialize;
use std::path::PathBuf;

/// The keys of `gantry.toml` that place the bar, with Gantry's defaults.
#[derive(Deserialize)]
#[serde(default)]
struct Placement {
    position: Edge,
    height: f64,
    /// `[top, right, bottom, left]`.
    margins: [f64; 4],
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            position: Edge::Bottom,
            height: 38.0,
            margins: [0.0, 6.0, 6.0, 6.0],
        }
    }
}

fn parse(raw: &str) -> BarHint {
    let p: Placement = toml::from_str(raw).unwrap_or_default();
    let gap = match p.position {
        Edge::Top => p.margins[0],
        _ => p.margins[2],
    };
    BarHint {
        edge: Some(p.position),
        size: Some(p.height + gap),
        along: None,
    }
}

fn dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The running Gantry's hint, or `None` when Gantry is not the bar.
fn live() -> Option<BarHint> {
    let sock = dir("GANTRY_RUNTIME_DIR")
        .or_else(|| dir("XDG_RUNTIME_DIR").map(|d| d.join("gantry")))?
        .join("gantry.sock");
    if !crate::ipc::answers(&sock) {
        return None;
    }
    let config = dir("GANTRY_CONFIG_DIR").or_else(|| {
        dir("XDG_CONFIG_HOME")
            .or_else(|| dir("HOME").map(|h| h.join(".config")))
            .map(|d| d.join("gantry"))
    })?;
    let raw = std::fs::read_to_string(config.join("gantry.toml")).unwrap_or_default();
    Some(parse(&raw))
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
        let bottom = parse("");
        assert_eq!((bottom.edge, bottom.size), (Some(Edge::Bottom), Some(44.0)));
        let top =
            parse("theme = \"nord\"\nposition = \"top\"\nheight = 30\nmargins = [4, 0, 9, 0]\n");
        assert_eq!((top.edge, top.size), (Some(Edge::Top), Some(34.0)));
        assert_eq!(parse("position = ").edge, Some(Edge::Bottom));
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
