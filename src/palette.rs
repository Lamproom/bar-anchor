//! The drawers' colors, shared by every app so they look like one family.
//! Text keeps 4.5:1 and lamps and marks 3:1 against every background they sit
//! on; the tests hold every built-in theme to it.
//!
//! GTK drawers get these as CSS tokens through `look` (the `gtk` feature),
//! overridden live whenever `$XDG_STATE_HOME/lamproom/palette.css` changes;
//! a drawer drawn some other way (an egui tray, WebKitGTK, cairo) reads
//! [`active`] or `$XDG_STATE_HOME/lamproom/theme.json`.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub type Rgb = (u8, u8, u8);

/// The panel, drawn at [`PANEL_ALPHA`] over whatever is behind it.
pub const PANEL: Rgb = (0x1e, 0x20, 0x24);
pub const PANEL_ALPHA: f64 = 0.96;
pub const BORDER: Rgb = (0x41, 0x46, 0x4e);
pub const TILE: Rgb = (0x2a, 0x2d, 0x32);
/// A hovered tile, the active tab, a selected row.
pub const TILE_HOVER: Rgb = (0x33, 0x37, 0x3d);
/// How much red a failed tile takes.
pub const FAILED_TINT: f64 = 0.10;
pub const MENU: Rgb = (0x1f, 0x22, 0x26);
/// Sunk into the panel: behind a log, a list, an entry.
pub const WELL: Rgb = (0x15, 0x17, 0x1a);
/// The empty part of a gauge or meter.
pub const TRACK: Rgb = (0x3a, 0x3e, 0x45);

pub const FG: Rgb = (0xc5, 0xc8, 0xc6);
/// Names and key hints: a step brighter than `FG`.
pub const BRIGHT: Rgb = (0xec, 0xee, 0xed);
pub const DIM: Rgb = (0x9e, 0xa6, 0xb2);
/// On a filled button, chip or bar.
pub const INK: Rgb = (0x1b, 0x1d, 0x20);

pub const ACCENT: Rgb = (0x88, 0xc0, 0xd0);
/// Good, done, healthy.
pub const GO: Rgb = (0xa3, 0xbe, 0x8c);
/// Heads up, busy, waiting.
pub const CAUTION: Rgb = (0xeb, 0xcb, 0x8b);
/// Active spend, warm highlight, orange accent.
pub const BURN: Rgb = (0xe2, 0x99, 0x80);
/// Failed, act now.
pub const STOP: Rgb = (0xea, 0x85, 0x8e);
pub const FROST: Rgb = (0x88, 0xc0, 0xd0);
pub const VIOLET: Rgb = (0xb4, 0x8e, 0xad);
pub const IDLE: Rgb = (0x8a, 0x91, 0x9c);
/// A key hint's letter sits on this.
pub const HINT: Rgb = (0x4b, 0x51, 0x5b);

/// Every token by its CSS name (`@ba_<name>`), for stylesheets and for
/// anything that recolors by name.
pub const TOKENS: [(&str, Rgb); 20] = [
    ("panel", PANEL),
    ("border", BORDER),
    ("tile", TILE),
    ("tile_hover", TILE_HOVER),
    ("menu", MENU),
    ("well", WELL),
    ("track", TRACK),
    ("fg", FG),
    ("bright", BRIGHT),
    ("dim", DIM),
    ("ink", INK),
    ("accent", ACCENT),
    ("go", GO),
    ("caution", CAUTION),
    ("burn", BURN),
    ("stop", STOP),
    ("frost", FROST),
    ("violet", VIOLET),
    ("idle", IDLE),
    ("hint", HINT),
];

/// Suite-wide theme presets synced across Gantry, drawers, Signal Box, and Daypress.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeId {
    #[default]
    Nord,
    Gruvbox,
    Catppuccin,
    Paper,
}

impl ThemeId {
    pub const ALL: [Self; 4] = [Self::Nord, Self::Gruvbox, Self::Catppuccin, Self::Paper];

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "nord" | "polar-night" | "dark" => Some(Self::Nord),
            "gruvbox" | "gruv" => Some(Self::Gruvbox),
            "catppuccin" | "catppuccin-mocha" | "mocha" => Some(Self::Catppuccin),
            "paper" | "warm-paper" | "warmpaper" | "light" => Some(Self::Paper),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nord => "nord",
            Self::Gruvbox => "gruvbox",
            Self::Catppuccin => "catppuccin",
            Self::Paper => "paper",
        }
    }

    /// Name expected by `daypress theme <name>`.
    pub fn daypress_name(self) -> &'static str {
        match self {
            Self::Paper => "warm-paper",
            other => other.as_str(),
        }
    }

    pub fn is_light(self) -> bool {
        matches!(self, Self::Paper)
    }
}

/// Complete color palette for one suite theme (drawers and bar host).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub id: ThemeId,
    pub panel: Rgb,
    pub panel_alpha: f64,
    pub border: Rgb,
    pub tile: Rgb,
    pub tile_hover: Rgb,
    pub menu: Rgb,
    pub well: Rgb,
    pub track: Rgb,
    pub fg: Rgb,
    pub bright: Rgb,
    pub dim: Rgb,
    pub ink: Rgb,
    pub accent: Rgb,
    pub go: Rgb,
    pub caution: Rgb,
    pub burn: Rgb,
    pub stop: Rgb,
    pub frost: Rgb,
    pub violet: Rgb,
    pub idle: Rgb,
    pub hint: Rgb,
    pub pill_bg: Rgb,
    pub pill_alpha: f64,
    pub pill_border: Rgb,
    pub pill_border_alpha: f64,
    pub hover_bg: Rgb,
    pub hover_alpha: f64,
    pub blue: Rgb,
}

impl Palette {
    pub const fn for_theme(id: ThemeId) -> Self {
        match id {
            ThemeId::Nord => Self {
                id,
                panel: PANEL,
                panel_alpha: PANEL_ALPHA,
                border: BORDER,
                tile: TILE,
                tile_hover: TILE_HOVER,
                menu: MENU,
                well: WELL,
                track: TRACK,
                fg: FG,
                bright: BRIGHT,
                dim: DIM,
                ink: INK,
                accent: ACCENT,
                go: GO,
                caution: CAUTION,
                burn: BURN,
                stop: STOP,
                frost: FROST,
                violet: VIOLET,
                idle: IDLE,
                hint: HINT,
                pill_bg: (0x28, 0x2a, 0x2e),
                pill_alpha: 0.88,
                pill_border: (0x4c, 0x56, 0x6a),
                pill_border_alpha: 0.58,
                hover_bg: (0x81, 0xa1, 0xc1),
                hover_alpha: 0.18,
                blue: (0x81, 0xa1, 0xc1),
            },
            ThemeId::Gruvbox => Self {
                id,
                panel: (0x22, 0x20, 0x1f),
                panel_alpha: 0.97,
                border: (0x5c, 0x52, 0x4b),
                tile: (0x2e, 0x2b, 0x29),
                tile_hover: (0x3a, 0x36, 0x33),
                menu: (0x24, 0x22, 0x20),
                well: (0x18, 0x17, 0x16),
                track: (0x42, 0x3d, 0x39),
                fg: (0xd5, 0xc4, 0xa1),
                bright: (0xeb, 0xdb, 0xb2),
                dim: (0xb2, 0xa4, 0x8f),
                ink: (0x1d, 0x20, 0x21),
                accent: (0x8a, 0xb0, 0xa2),
                go: (0xb8, 0xbb, 0x26),
                caution: (0xfa, 0xbd, 0x2f),
                burn: (0xfe, 0x8f, 0x3c),
                stop: (0xfc, 0x7b, 0x69),
                frost: (0x8a, 0xb0, 0xa2),
                violet: (0xd3, 0x86, 0x9b),
                idle: (0x92, 0x83, 0x74),
                hint: (0x50, 0x49, 0x45),
                pill_bg: (0x28, 0x28, 0x28),
                pill_alpha: 0.90,
                pill_border: (0x7c, 0x6f, 0x64),
                pill_border_alpha: 0.55,
                hover_bg: (0x83, 0xa5, 0x98),
                hover_alpha: 0.18,
                blue: (0x45, 0x85, 0x88),
            },
            ThemeId::Catppuccin => Self {
                id,
                panel: (0x18, 0x18, 0x25),
                panel_alpha: 0.96,
                border: (0x45, 0x47, 0x5a),
                tile: (0x23, 0x24, 0x36),
                tile_hover: (0x2e, 0x30, 0x44),
                menu: (0x1a, 0x1b, 0x2a),
                well: (0x11, 0x11, 0x1b),
                track: (0x38, 0x3a, 0x4d),
                fg: (0xcd, 0xd6, 0xf4),
                bright: (0xf5, 0xf7, 0xff),
                dim: (0x9e, 0xa6, 0xc2),
                ink: (0x11, 0x11, 0x1b),
                accent: (0x89, 0xdc, 0xeb),
                go: (0xa6, 0xe3, 0xa1),
                caution: (0xf9, 0xe2, 0xaf),
                burn: (0xfa, 0xb3, 0x87),
                stop: (0xf3, 0x8b, 0xa8),
                frost: (0x89, 0xdc, 0xeb),
                violet: (0xcb, 0xa6, 0xf7),
                idle: (0x8b, 0x91, 0xab),
                hint: (0x45, 0x47, 0x5a),
                pill_bg: (0x1e, 0x1e, 0x2e),
                pill_alpha: 0.88,
                pill_border: (0x6c, 0x70, 0x86),
                pill_border_alpha: 0.55,
                hover_bg: (0x89, 0xb4, 0xfa),
                hover_alpha: 0.18,
                blue: (0x89, 0xb4, 0xfa),
            },
            ThemeId::Paper => Self {
                id,
                panel: (0xf7, 0xf3, 0xea),
                panel_alpha: 0.98,
                border: (0xbf, 0xb5, 0xa3),
                tile: (0xec, 0xe6, 0xd8),
                tile_hover: (0xe2, 0xda, 0xc8),
                menu: (0xfa, 0xf7, 0xf0),
                well: (0xe6, 0xdf, 0xd1),
                track: (0xcf, 0xc6, 0xb5),
                fg: (0x33, 0x2f, 0x28),
                bright: (0x1b, 0x18, 0x14),
                dim: (0x5a, 0x53, 0x47),
                ink: (0xfa, 0xf7, 0xf0),
                accent: (0x23, 0x5b, 0x6e),
                go: (0x3c, 0x61, 0x24),
                caution: (0x78, 0x50, 0x0b),
                burn: (0x93, 0x3f, 0x18),
                stop: (0x99, 0x28, 0x37),
                frost: (0x23, 0x5b, 0x6e),
                violet: (0x68, 0x3d, 0x6c),
                idle: (0x6b, 0x63, 0x56),
                hint: (0xcf, 0xc6, 0xb5),
                pill_bg: (0xf6, 0xf2, 0xe9),
                pill_alpha: 0.94,
                pill_border: (0x78, 0x6c, 0x5c),
                pill_border_alpha: 0.42,
                hover_bg: (0x4f, 0x73, 0x9e),
                hover_alpha: 0.15,
                blue: (0x3f, 0x62, 0x8c),
            },
        }
    }

    pub fn tokens(&self) -> [(&'static str, Rgb); 20] {
        [
            ("panel", self.panel),
            ("border", self.border),
            ("tile", self.tile),
            ("tile_hover", self.tile_hover),
            ("menu", self.menu),
            ("well", self.well),
            ("track", self.track),
            ("fg", self.fg),
            ("bright", self.bright),
            ("dim", self.dim),
            ("ink", self.ink),
            ("accent", self.accent),
            ("go", self.go),
            ("caution", self.caution),
            ("burn", self.burn),
            ("stop", self.stop),
            ("frost", self.frost),
            ("violet", self.violet),
            ("idle", self.idle),
            ("hint", self.hint),
        ]
    }

    /// The tokens as GTK `@define-color ba_<name>` lines. The panel carries its alpha.
    pub fn css_tokens(&self) -> String {
        let mut s = String::new();
        for (name, c) in self.tokens() {
            let value = if name == "panel" {
                rgba(c, self.panel_alpha)
            } else {
                hex(c)
            };
            s.push_str(&format!("@define-color ba_{name} {value};\n"));
        }
        s
    }

    /// Generated stylesheet written to `$XDG_STATE_HOME/lamproom/palette.css`.
    /// Overrides `@ba_*` tokens live and softens drop shadows on light themes.
    pub fn override_css(&self) -> String {
        let mut s = format!(
            "/* Generated by Lamproom (theme: {}). Do not edit; user overrides belong in ~/.config/bar-anchor/style.css. */\n",
            self.id.as_str()
        );
        s.push_str(&self.css_tokens());
        if self.id.is_light() {
            s.push_str(
                ".panel { box-shadow: 0 18px 42px rgba(27, 24, 20, 0.18), 0 0 0 1px rgba(27, 24, 20, 0.10); }\n\
                 .menu { box-shadow: 0 12px 30px rgba(27, 24, 20, 0.18); }\n",
            );
        }
        s
    }

    /// Serialized theme state for non-GTK consumers (Signal Box, Waybill, Depot).
    pub fn to_theme_json(&self) -> String {
        let mut colors = serde_json::Map::new();
        for (name, c) in self.tokens() {
            colors.insert(name.to_owned(), serde_json::Value::String(hex(c)));
        }
        colors.insert(
            "panel_rgba".to_owned(),
            serde_json::Value::String(rgba(self.panel, self.panel_alpha)),
        );
        colors.insert(
            "pill_bg".to_owned(),
            serde_json::Value::String(rgba(self.pill_bg, self.pill_alpha)),
        );
        colors.insert(
            "pill_border".to_owned(),
            serde_json::Value::String(rgba(self.pill_border, self.pill_border_alpha)),
        );
        colors.insert(
            "hover_bg".to_owned(),
            serde_json::Value::String(rgba(self.hover_bg, self.hover_alpha)),
        );
        colors.insert("blue".to_owned(), serde_json::Value::String(hex(self.blue)));
        let doc = serde_json::json!({
            "theme": self.id.as_str(),
            "light": self.id.is_light(),
            "panel_alpha": self.panel_alpha,
            "colors": colors,
        });
        serde_json::to_string_pretty(&doc).expect("theme json serializes") + "\n"
    }
}

pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let m = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// 0..1 channels, for cairo and egui.
pub const fn unit(c: Rgb) -> (f64, f64, f64) {
    (c.0 as f64 / 255.0, c.1 as f64 / 255.0, c.2 as f64 / 255.0)
}

/// `#rrggbb`.
pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

/// `rgba(r, g, b, a)`.
pub fn rgba(c: Rgb, alpha: f64) -> String {
    format!("rgba({}, {}, {}, {alpha})", c.0, c.1, c.2)
}

/// The default Nord tokens as GTK `@define-color ba_<name>` lines.
pub fn css_tokens() -> String {
    Palette::for_theme(ThemeId::Nord).css_tokens()
}

/// Directory holding generated Lamproom theme files (`$XDG_STATE_HOME/lamproom`).
/// `BAR_ANCHOR_STATE_DIR` overrides it for isolated tests.
pub fn state_dir() -> Option<PathBuf> {
    if let Some(ov) = std::env::var_os("BAR_ANCHOR_STATE_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(ov));
    }
    if let Some(xdg) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("lamproom"));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return Some(
            PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("lamproom"),
        );
    }
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("lamproom"))
}

/// Path to `$XDG_STATE_HOME/lamproom/theme.json`.
pub fn theme_json_path() -> Option<PathBuf> {
    state_dir().map(|d| d.join("theme.json"))
}

/// Path to `$XDG_STATE_HOME/lamproom/palette.css`.
pub fn theme_css_path() -> Option<PathBuf> {
    state_dir().map(|d| d.join("palette.css"))
}

/// Active theme stored in `theme.json`, defaulting to [`ThemeId::Nord`].
pub fn active_theme() -> ThemeId {
    let Some(path) = theme_json_path() else {
        return ThemeId::Nord;
    };
    read_theme_file(&path).unwrap_or(ThemeId::Nord)
}

/// Active palette stored in `theme.json`, defaulting to Nord.
pub fn active() -> Palette {
    Palette::for_theme(active_theme())
}

fn read_theme_file(path: &Path) -> Option<ThemeId> {
    let raw = std::fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    val.get("theme")
        .and_then(serde_json::Value::as_str)
        .and_then(ThemeId::parse)
}

/// Writes `theme.json` and `palette.css` atomically into [`state_dir`].
pub fn write_active(id: ThemeId) -> anyhow::Result<PathBuf> {
    let dir = state_dir().ok_or_else(|| anyhow::anyhow!("cannot determine Lamproom state dir"))?;
    write_theme_to(&dir, id)
}

/// Writes `theme.json` and `palette.css` atomically into `dir`.
pub fn write_theme_to(dir: &Path, id: ThemeId) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let pal = Palette::for_theme(id);
    let json_path = dir.join("theme.json");
    let css_path = dir.join("palette.css");
    write_atomic(&json_path, pal.to_theme_json().as_bytes())?;
    write_atomic(&css_path, pal.override_css().as_bytes())?;
    Ok(json_path)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("path has no parent: {}", path.display()))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("tmp");
    let tmp = parent.join(format!(".{name}.tmp.{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    #[cfg(windows)]
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// WCAG contrast, 1 to 21.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let lum = |c: Rgb| {
        let l = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * l(c.0) + 0.7152 * l(c.1) + 0.0722 * l(c.2)
    };
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything text and marks sit on for one palette.
    fn backgrounds(p: &Palette) -> Vec<(&'static str, Rgb)> {
        let behind = if p.id.is_light() {
            (0, 0, 0)
        } else {
            (255, 255, 255)
        };
        let panel = mix(behind, p.panel, p.panel_alpha);
        vec![
            ("panel", p.panel),
            ("panel worst", panel),
            ("tile", p.tile),
            ("hover, active tab, selected row", p.tile_hover),
            ("failed tile", mix(p.tile, p.stop, FAILED_TINT)),
            ("menu", p.menu),
            ("well", p.well),
            ("caution strip", mix(panel, p.caution, 0.07)),
            ("stop strip", mix(panel, p.stop, 0.08)),
        ]
    }

    #[test]
    fn text_is_readable_on_everything_for_all_themes() {
        for id in ThemeId::ALL {
            let p = Palette::for_theme(id);
            let name = id.as_str();
            for (on, bg) in backgrounds(&p) {
                for (tok, c) in [
                    ("fg", p.fg),
                    ("bright", p.bright),
                    ("dim", p.dim),
                    ("go", p.go),
                    ("caution", p.caution),
                    ("burn", p.burn),
                    ("stop", p.stop),
                    ("frost", p.frost),
                ] {
                    let r = contrast(c, bg);
                    assert!(r >= 4.5, "{name}: {tok} on {on}: {r:.2}");
                }
            }
            let r_hint = contrast(p.bright, p.hint);
            assert!(r_hint >= 4.5, "{name}: bright on hint: {r_hint:.2}");
            for (tok, fill) in [
                ("stop", p.stop),
                ("frost", p.frost),
                ("go", p.go),
                ("caution", p.caution),
                ("burn", p.burn),
                ("violet", p.violet),
                ("accent", p.accent),
            ] {
                let r = contrast(p.ink, fill);
                assert!(r >= 4.5, "{name}: ink on {tok}: {r:.2}");
            }
        }
    }

    #[test]
    fn lamps_are_visible_on_everything_for_all_themes() {
        for id in ThemeId::ALL {
            let p = Palette::for_theme(id);
            let name = id.as_str();
            // sRGB interpolation reaches the same visual contrast at 0.75 on light paper
            // as at 0.55 on dark grounds.
            let pulse_t = if id.is_light() { 0.75 } else { 0.55 };
            for (on, bg) in backgrounds(&p) {
                let dimmest_pulse = mix(bg, p.caution, pulse_t);
                for (tok, c) in [
                    ("idle", p.idle),
                    ("go", p.go),
                    ("caution", p.caution),
                    ("burn", p.burn),
                    ("stop", p.stop),
                    ("frost", p.frost),
                    ("violet", p.violet),
                    ("pulse", dimmest_pulse),
                ] {
                    let r = contrast(c, bg);
                    assert!(r >= 3.0, "{name}: {tok} on {on}: {r:.2}");
                }
            }
        }
    }

    #[test]
    fn tokens_are_css() {
        let css = css_tokens();
        assert!(css.contains("@define-color ba_panel rgba(30, 32, 36, 0.96);"));
        assert!(css.contains("@define-color ba_stop #ea858e;"));
        assert!(css.contains("@define-color ba_burn #e29980;"));
        assert_eq!(css.lines().count(), TOKENS.len());
    }

    #[test]
    fn theme_round_trip_and_json() {
        assert_eq!(ThemeId::parse("warm-paper"), Some(ThemeId::Paper));
        assert_eq!(
            ThemeId::parse("catppuccin-mocha"),
            Some(ThemeId::Catppuccin)
        );
        assert_eq!(ThemeId::Paper.daypress_name(), "warm-paper");
        assert!(ThemeId::Paper.is_light());
        assert!(!ThemeId::Nord.is_light());

        let dir = std::env::temp_dir().join(format!("ba-theme-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let json_path = write_theme_to(&dir, ThemeId::Gruvbox).unwrap();
        assert_eq!(read_theme_file(&json_path), Some(ThemeId::Gruvbox));
        let json_val: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert_eq!(json_val["theme"], "gruvbox");
        assert_eq!(json_val["light"], false);
        assert!(json_val["colors"]["burn"].is_string());
        let css = std::fs::read_to_string(dir.join("palette.css")).unwrap();
        assert!(css.contains("@define-color ba_panel rgba(34, 32, 31, 0.97);"));

        write_theme_to(&dir, ThemeId::Paper).unwrap();
        let paper_css = std::fs::read_to_string(dir.join("palette.css")).unwrap();
        assert!(paper_css.contains(".panel { box-shadow:"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contrast_is_wcag_s() {
        assert!((contrast((255, 255, 255), (0, 0, 0)) - 21.0).abs() < 0.01);
        assert!((contrast((0x77, 0x77, 0x77), (255, 255, 255)) - 4.48).abs() < 0.01);
    }
}
