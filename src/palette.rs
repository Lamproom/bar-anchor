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

/// Recessed chrome rail for wide boards, desktop windows, sidebars, topbars, and docks.
pub const RAIL: Rgb = (0x18, 0x1a, 0x1e);
/// The panel, drawn at [`PANEL_ALPHA`] over whatever is behind it.
pub const PANEL: Rgb = (0x1e, 0x20, 0x24);
pub const PANEL_ALPHA: f64 = 0.96;
pub const BORDER: Rgb = (0x41, 0x46, 0x4e);
pub const TILE: Rgb = (0x2a, 0x2d, 0x32);
/// A hovered tile, the active tab, a selected row.
pub const TILE_HOVER: Rgb = (0x33, 0x37, 0x3d);
/// How much red a failed tile takes.
pub const FAILED_TINT: f64 = 0.10;
/// How much accent a selected tile takes (verified >= 4.5:1 across all themes).
pub const SELECTED_TILE_TINT: f64 = 0.08;
/// How much accent a selected row takes (verified >= 4.5:1 across all themes).
pub const SELECTED_ROW_TINT: f64 = 0.12;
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
pub const TOKENS: [(&str, Rgb); 21] = [
    ("panel", PANEL),
    ("rail", RAIL),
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
#[serde(rename_all = "kebab-case")]
pub enum ThemeId {
    #[default]
    Nord,
    Gruvbox,
    Catppuccin,
    TokyoNight,
    RosePine,
    Kanagawa,
    Paper,
    Latte,
}

impl ThemeId {
    pub const ALL: [Self; 8] = [
        Self::Nord,
        Self::Gruvbox,
        Self::Catppuccin,
        Self::TokyoNight,
        Self::RosePine,
        Self::Kanagawa,
        Self::Paper,
        Self::Latte,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "nord" | "polar-night" | "dark" => Some(Self::Nord),
            "gruvbox" | "gruv" => Some(Self::Gruvbox),
            "catppuccin" | "catppuccin-mocha" | "mocha" => Some(Self::Catppuccin),
            "tokyo-night" | "tokyonight" | "tokyo" => Some(Self::TokyoNight),
            "rose-pine" | "rosepine" | "rose" => Some(Self::RosePine),
            "kanagawa" | "wave" => Some(Self::Kanagawa),
            "paper" | "warm-paper" | "warmpaper" | "light" => Some(Self::Paper),
            "latte" | "catppuccin-latte" => Some(Self::Latte),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nord => "nord",
            Self::Gruvbox => "gruvbox",
            Self::Catppuccin => "catppuccin",
            Self::TokyoNight => "tokyo-night",
            Self::RosePine => "rose-pine",
            Self::Kanagawa => "kanagawa",
            Self::Paper => "paper",
            Self::Latte => "latte",
        }
    }

    /// Short display label for UI cards and bar tooltips.
    pub fn label(self) -> &'static str {
        match self {
            Self::Nord => "Nord",
            Self::Gruvbox => "Gruvbox",
            Self::Catppuccin => "Mocha",
            Self::TokyoNight => "Tokyo Night",
            Self::RosePine => "Rose Pine",
            Self::Kanagawa => "Kanagawa",
            Self::Paper => "Paper",
            Self::Latte => "Latte",
        }
    }

    /// Next theme in [`Self::ALL`], wrapping around.
    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    /// Name expected by `daypress theme <name>`.
    pub fn daypress_name(self) -> &'static str {
        match self {
            Self::Paper => "warm-paper",
            other => other.as_str(),
        }
    }

    pub fn is_light(self) -> bool {
        matches!(self, Self::Paper | Self::Latte)
    }
}

/// Complete color palette for one suite theme (drawers and bar host).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub id: ThemeId,
    pub panel: Rgb,
    pub panel_alpha: f64,
    pub rail: Rgb,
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
                rail: RAIL,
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
                rail: (0x1c, 0x1a, 0x19),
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
                rail: (0x14, 0x14, 0x20),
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
            ThemeId::TokyoNight => Self {
                id,
                panel: (0x1a, 0x1b, 0x26),
                panel_alpha: 0.96,
                rail: (0x16, 0x17, 0x21),
                border: (0x41, 0x48, 0x68),
                tile: (0x24, 0x28, 0x3b),
                tile_hover: (0x2f, 0x35, 0x49),
                menu: (0x1d, 0x1e, 0x2b),
                well: (0x13, 0x14, 0x1c),
                track: (0x3b, 0x42, 0x61),
                fg: (0xc0, 0xca, 0xf5),
                bright: (0xee, 0xf2, 0xff),
                dim: (0x9a, 0xa5, 0xce),
                ink: (0x15, 0x16, 0x1e),
                accent: (0x7d, 0xcf, 0xff),
                go: (0x9e, 0xce, 0x6a),
                caution: (0xe6, 0xb9, 0x74),
                burn: (0xff, 0x9e, 0x64),
                stop: (0xf7, 0x76, 0x8e),
                frost: (0x7d, 0xcf, 0xff),
                violet: (0xbb, 0x9a, 0xf7),
                idle: (0x8c, 0x95, 0xb8),
                hint: (0x41, 0x48, 0x68),
                pill_bg: (0x1f, 0x23, 0x35),
                pill_alpha: 0.90,
                pill_border: (0x56, 0x5f, 0x89),
                pill_border_alpha: 0.55,
                hover_bg: (0x7a, 0xa2, 0xf7),
                hover_alpha: 0.18,
                blue: (0x7a, 0xa2, 0xf7),
            },
            ThemeId::RosePine => Self {
                id,
                panel: (0x19, 0x17, 0x24),
                panel_alpha: 0.96,
                rail: (0x15, 0x13, 0x1f),
                border: (0x40, 0x3d, 0x52),
                tile: (0x23, 0x20, 0x33),
                tile_hover: (0x2d, 0x2a, 0x40),
                menu: (0x1c, 0x19, 0x29),
                well: (0x12, 0x10, 0x1b),
                track: (0x39, 0x35, 0x52),
                fg: (0xe0, 0xde, 0xf4),
                bright: (0xfa, 0xf4, 0xed),
                dim: (0xa8, 0xa3, 0xbe),
                ink: (0x19, 0x17, 0x24),
                accent: (0x9c, 0xcf, 0xd8),
                go: (0x95, 0xb8, 0xa4),
                caution: (0xf6, 0xc1, 0x77),
                burn: (0xeb, 0xbc, 0xba),
                stop: (0xeb, 0x6f, 0x92),
                frost: (0x9c, 0xcf, 0xd8),
                violet: (0xc4, 0xa7, 0xe7),
                idle: (0x90, 0x8c, 0xaa),
                hint: (0x40, 0x3d, 0x52),
                pill_bg: (0x1f, 0x1d, 0x2e),
                pill_alpha: 0.90,
                pill_border: (0x52, 0x4f, 0x67),
                pill_border_alpha: 0.58,
                hover_bg: (0xc4, 0xa7, 0xe7),
                hover_alpha: 0.18,
                blue: (0x6e, 0x9b, 0xc5),
            },
            ThemeId::Kanagawa => Self {
                id,
                panel: (0x1f, 0x1f, 0x28),
                panel_alpha: 0.97,
                rail: (0x1a, 0x1a, 0x22),
                border: (0x54, 0x54, 0x6d),
                tile: (0x2a, 0x2a, 0x37),
                tile_hover: (0x36, 0x36, 0x46),
                menu: (0x22, 0x22, 0x2d),
                well: (0x16, 0x16, 0x1d),
                track: (0x43, 0x43, 0x58),
                fg: (0xdc, 0xd7, 0xba),
                bright: (0xf2, 0xec, 0xbc),
                dim: (0xa8, 0xa3, 0x91),
                ink: (0x16, 0x16, 0x1d),
                accent: (0x7f, 0xb4, 0xca),
                go: (0x98, 0xbb, 0x6c),
                caution: (0xe6, 0xc3, 0x84),
                burn: (0xff, 0xa0, 0x66),
                stop: (0xff, 0x7c, 0x82),
                frost: (0x7f, 0xb4, 0xca),
                violet: (0xa9, 0x94, 0xcc),
                idle: (0x8e, 0x8a, 0x9c),
                hint: (0x4c, 0x4c, 0x63),
                pill_bg: (0x25, 0x25, 0x30),
                pill_alpha: 0.90,
                pill_border: (0x62, 0x62, 0x7d),
                pill_border_alpha: 0.55,
                hover_bg: (0x7e, 0x9c, 0xd8),
                hover_alpha: 0.18,
                blue: (0x7e, 0x9c, 0xd8),
            },
            ThemeId::Paper => Self {
                id,
                panel: (0xf7, 0xf3, 0xea),
                panel_alpha: 0.98,
                rail: (0xea, 0xe3, 0xd5),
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
            ThemeId::Latte => Self {
                id,
                panel: (0xef, 0xf1, 0xf5),
                panel_alpha: 0.98,
                rail: (0xe3, 0xe6, 0xee),
                border: (0xac, 0xb0, 0xbe),
                tile: (0xe6, 0xe9, 0xef),
                tile_hover: (0xdc, 0xe0, 0xe8),
                menu: (0xf5, 0xf7, 0xfa),
                well: (0xdf, 0xe3, 0xeb),
                track: (0xcc, 0xd0, 0xda),
                fg: (0x3c, 0x3f, 0x52),
                bright: (0x1e, 0x20, 0x30),
                dim: (0x56, 0x5a, 0x6e),
                ink: (0xf7, 0xf9, 0xfc),
                accent: (0x17, 0x61, 0x78),
                go: (0x2c, 0x66, 0x22),
                caution: (0x7c, 0x52, 0x06),
                burn: (0x9e, 0x43, 0x12),
                stop: (0xad, 0x22, 0x3e),
                frost: (0x17, 0x61, 0x78),
                violet: (0x6e, 0x36, 0xa8),
                idle: (0x64, 0x68, 0x7d),
                hint: (0xcc, 0xd0, 0xda),
                pill_bg: (0xef, 0xf1, 0xf5),
                pill_alpha: 0.94,
                pill_border: (0x7c, 0x7f, 0x93),
                pill_border_alpha: 0.45,
                hover_bg: (0x1e, 0x66, 0xf5),
                hover_alpha: 0.14,
                blue: (0x1e, 0x66, 0xf5),
            },
        }
    }

    pub fn tokens(&self) -> [(&'static str, Rgb); 21] {
        [
            ("panel", self.panel),
            ("rail", self.rail),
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

    /// Subtle backdrop scrim behind an anchored drawer.
    pub fn scrim_subtle_rgba(&self) -> &'static str {
        if self.id.is_light() {
            "rgba(27, 24, 20, 0.14)"
        } else {
            "rgba(10, 12, 16, 0.26)"
        }
    }

    /// Strong backdrop scrim behind an open drawer.
    pub fn scrim_strong_rgba(&self) -> &'static str {
        if self.id.is_light() {
            "rgba(27, 24, 20, 0.28)"
        } else {
            "rgba(10, 12, 16, 0.48)"
        }
    }

    /// Zero-alpha backdrop scrim color matching the theme's scrim RGB.
    pub fn scrim_transparent_rgba(&self) -> &'static str {
        if self.id.is_light() {
            "rgba(27, 24, 20, 0)"
        } else {
            "rgba(10, 12, 16, 0)"
        }
    }

    /// Formats a backdrop scrim color at `alpha` (clamped to `0.0..=MAX_SCRIM_DARKNESS`).
    pub fn scrim_rgba(&self, alpha: f64) -> String {
        let clamped = if alpha.is_finite() {
            alpha.clamp(0.0, crate::config::MAX_SCRIM_DARKNESS)
        } else {
            0.0
        };
        let formatted = format!("{clamped:.3}");
        let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
        let a = if trimmed.is_empty() || trimmed == "-0" {
            "0"
        } else {
            trimmed
        };
        if self.id.is_light() {
            format!("rgba(27, 24, 20, {a})")
        } else {
            format!("rgba(10, 12, 16, {a})")
        }
    }

    /// Generated stylesheet written to `$XDG_STATE_HOME/lamproom/palette.css`.
    /// Overrides `@ba_*` tokens live and softens drop shadows and scrims on light themes.
    pub fn override_css(&self) -> String {
        self.override_css_with(&crate::config::Config::default())
    }

    /// Generated stylesheet including custom scrim darkness overrides from `cfg`.
    pub fn override_css_with(&self, cfg: &crate::config::Config) -> String {
        self.override_css_with_scrim(cfg, false)
    }

    /// Generated stylesheet including custom scrim darkness overrides from `cfg`.
    /// When `compositor_scrim` is true, GTK drawer backdrop tint is zeroed out
    /// while keeping the `.scrim` class active for `.panel` rules.
    pub fn override_css_with_scrim(
        &self,
        cfg: &crate::config::Config,
        compositor_scrim: bool,
    ) -> String {
        let mut s = format!(
            "/* Generated by Lamproom (theme: {}). Do not edit; user overrides belong in ~/.config/bar-anchor/style.css. */\n",
            self.id.as_str()
        );
        s.push_str(&self.css_tokens());
        if self.id.is_light() {
            s.push_str(
                ".panel { box-shadow: 0 22px 52px rgba(27, 24, 20, 0.22), 0 0 0 1px rgba(27, 24, 20, 0.12), inset 0 1px 0 rgba(255, 255, 255, 0.72); }\n\
                 .menu { box-shadow: 0 14px 34px rgba(27, 24, 20, 0.20); }\n",
            );
        }
        if compositor_scrim {
            let color = self.scrim_transparent_rgba();
            s.push_str(&format!(
                "window.drawer.scrim {{ background: {color}; }}\n\
                 window.drawer.scrim.scrim-strong {{ background: {color}; }}\n"
            ));
        } else if let Some(d) = cfg.scrim_darkness {
            let color = self.scrim_rgba(d);
            s.push_str(&format!(
                "window.drawer.scrim {{ background: {color}; }}\n\
                 window.drawer.scrim.scrim-strong {{ background: {color}; }}\n"
            ));
        } else if self.id.is_light() {
            s.push_str(&format!(
                "window.drawer.scrim {{ background: {}; }}\n\
                 window.drawer.scrim.scrim-strong {{ background: {}; }}\n",
                self.scrim_subtle_rgba(),
                self.scrim_strong_rgba(),
            ));
        }
        s
    }

    /// Serialized theme state for non-GTK consumers (Signal Box, Waybill, Depot).
    pub fn to_theme_json(&self) -> String {
        self.to_theme_json_with(&crate::config::Config::default())
    }

    /// Serialized theme state including the active suite drawer configuration.
    pub fn to_theme_json_with(&self, cfg: &crate::config::Config) -> String {
        self.to_theme_json_with_scrim(cfg, false)
    }

    /// Serialized theme state including the active suite drawer configuration.
    /// When `compositor_scrim` is true, `colors.scrim_subtle` and `colors.scrim_strong`
    /// use zero alpha so non-GTK drawers do not double-tint over Roadbed's scrim.
    pub fn to_theme_json_with_scrim(
        &self,
        cfg: &crate::config::Config,
        compositor_scrim: bool,
    ) -> String {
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
        let (scrim_subtle, scrim_strong) = if compositor_scrim {
            let color = self.scrim_transparent_rgba();
            (color.to_owned(), color.to_owned())
        } else if let Some(d) = cfg.scrim_darkness {
            let color = self.scrim_rgba(d);
            (color.clone(), color)
        } else {
            (
                self.scrim_subtle_rgba().to_owned(),
                self.scrim_strong_rgba().to_owned(),
            )
        };
        colors.insert(
            "scrim_subtle".to_owned(),
            serde_json::Value::String(scrim_subtle),
        );
        colors.insert(
            "scrim_strong".to_owned(),
            serde_json::Value::String(scrim_strong),
        );
        colors.insert("blue".to_owned(), serde_json::Value::String(hex(self.blue)));
        let doc = serde_json::json!({
            "theme": self.id.as_str(),
            "light": self.id.is_light(),
            "panel_alpha": self.panel_alpha,
            "colors": colors,
            "drawer": {
                "scale": cfg.scale.as_str(),
                "scale_factor": cfg.scale.factor(),
                "auto_width": cfg.auto_width,
                "scrim": cfg.scrim.as_str(),
                "scrim_enabled": cfg.scrim_enabled(),
                "scrim_darkness": cfg.effective_scrim_darkness(self.id.is_light()),
                "scrim_blur": cfg.active_scrim_blur(),
                "compositor_scrim": compositor_scrim,
                "panel_alpha": cfg.clamped_panel_alpha(),
            },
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

#[derive(Deserialize)]
struct ThemeHeader {
    theme: Option<String>,
}

fn read_theme_file(path: &Path) -> Option<ThemeId> {
    let raw = std::fs::read_to_string(path).ok()?;
    parse_theme_header(&raw)
}

fn parse_theme_header(raw: &str) -> Option<ThemeId> {
    let header: ThemeHeader = serde_json::from_str(raw).ok()?;
    header.theme.as_deref().and_then(ThemeId::parse)
}

/// Returns true when the active Roadbed compositor owns the drawer scrim fade
/// and `BAR_ANCHOR_STATE_DIR` is not overriding state for an isolated test run.
pub fn compositor_owns_scrim() -> bool {
    std::env::var_os("BAR_ANCHOR_STATE_DIR").is_none() && crate::roadbed::supports_scrim_fade()
}

/// Writes `theme.json` and `palette.css` atomically into [`state_dir`].
pub fn write_active(id: ThemeId) -> anyhow::Result<PathBuf> {
    write_active_with_scrim(id, compositor_owns_scrim())
}

/// Writes `theme.json` and `palette.css` atomically into [`state_dir`] with an
/// explicit `compositor_scrim` ownership flag.
pub fn write_active_with_scrim(id: ThemeId, compositor_scrim: bool) -> anyhow::Result<PathBuf> {
    let dir = state_dir().ok_or_else(|| anyhow::anyhow!("cannot determine Lamproom state dir"))?;
    let cfg = crate::config::Config::load();
    write_theme_to_with_scrim(&dir, id, &cfg, compositor_scrim)
}

/// Applies `id` across the suite: writes `theme.json` and `palette.css`
/// atomically (hot-reloading GTK drawers, Gantry, and watchers), and when
/// `sync_wallpaper` is true and `BAR_ANCHOR_STATE_DIR` is unset, spawns
/// `daypress theme <name>` detached so the UI never blocks.
pub fn apply_suite(id: ThemeId, sync_wallpaper: bool) -> anyhow::Result<PathBuf> {
    let path = write_active(id)?;
    if sync_wallpaper && std::env::var_os("BAR_ANCHOR_STATE_DIR").is_none() {
        let mut cmd = std::process::Command::new("daypress");
        cmd.args(["theme", id.daypress_name()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        if let Ok(mut child) = cmd.spawn() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
    Ok(path)
}

/// Writes `theme.json` and `palette.css` atomically into `dir`.
pub fn write_theme_to(dir: &Path, id: ThemeId) -> anyhow::Result<PathBuf> {
    let cfg = crate::config::Config::load();
    write_theme_to_with(dir, id, &cfg)
}

pub(crate) fn write_theme_to_with(
    dir: &Path,
    id: ThemeId,
    cfg: &crate::config::Config,
) -> anyhow::Result<PathBuf> {
    write_theme_to_with_scrim(dir, id, cfg, false)
}

pub(crate) fn write_theme_to_with_scrim(
    dir: &Path,
    id: ThemeId,
    cfg: &crate::config::Config,
    compositor_scrim: bool,
) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let pal = Palette::for_theme(id);
    let json_path = dir.join("theme.json");
    let css_path = dir.join("palette.css");
    write_atomic(
        &json_path,
        pal.to_theme_json_with_scrim(cfg, compositor_scrim)
            .as_bytes(),
    )?;
    write_atomic(
        &css_path,
        pal.override_css_with_scrim(cfg, compositor_scrim)
            .as_bytes(),
    )?;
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
            ("rail", p.rail),
            ("tile", p.tile),
            ("hover, active tab", p.tile_hover),
            ("selected tile", mix(p.tile, p.accent, SELECTED_TILE_TINT)),
            ("selected row", mix(p.menu, p.accent, SELECTED_ROW_TINT)),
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
    fn kit_surfaces_and_strokes_hold_wcag_for_all_themes() {
        for id in ThemeId::ALL {
            let p = Palette::for_theme(id);
            let name = id.as_str();
            let tones = [
                ("go", p.go),
                ("caution", p.caution),
                ("burn", p.burn),
                ("stop", p.stop),
                ("frost", p.frost),
            ];
            for (bg_name, bg) in [("tile", p.tile), ("well", p.well)] {
                for (tok, c) in tones {
                    let pill_bg = mix(bg, c, 0.06);
                    let r = contrast(c, pill_bg);
                    assert!(r >= 4.5, "{name}: kit badge {tok} on {bg_name}: {r:.2}");
                }
                let rv = contrast(p.violet, bg);
                assert!(rv >= 4.5, "{name}: kit badge violet on {bg_name}: {rv:.2}");
                let cb = mix(bg, p.caution, 0.72);
                let rcb = contrast(cb, bg);
                assert!(
                    rcb >= 3.0,
                    "{name}: kit badge caution border on {bg_name}: {rcb:.2}"
                );
                let dash = mix(bg, p.idle, 0.85);
                let rd = contrast(dash, bg);
                assert!(
                    rd >= 3.0,
                    "{name}: dashed idle stroke on {bg_name}: {rd:.2}"
                );
                let plain_border = mix(bg, p.fg, 0.65);
                let rp = contrast(plain_border, bg);
                assert!(rp >= 3.0, "{name}: plain node border on {bg_name}: {rp:.2}");
            }
            for (card_name, card_bg) in [
                ("tint go", mix(p.tile, p.go, 0.06)),
                ("tint frost", mix(p.tile, p.frost, 0.06)),
                ("tint caution", mix(p.tile, p.caution, 0.06)),
                ("tint burn", mix(p.tile, p.burn, 0.07)),
                ("tint stop", mix(p.tile, p.stop, 0.07)),
                ("selected", mix(p.tile, p.accent, 0.08)),
            ] {
                for (txt, c) in [("fg", p.fg), ("bright", p.bright), ("dim", p.dim)] {
                    let r = contrast(c, card_bg);
                    assert!(r >= 4.5, "{name}: {txt} on {card_name}: {r:.2}");
                }
                for (tok, c) in tones {
                    let r = contrast(c, card_bg);
                    assert!(
                        r >= 4.5,
                        "{name}: outline badge {tok} on {card_name}: {r:.2}"
                    );
                }
                // Violet badges on tinted/selected cards keep a @ba_well fill.
                let rvw = contrast(p.violet, p.well);
                assert!(
                    rvw >= 4.5,
                    "{name}: violet badge well fill on {card_name}: {rvw:.2}"
                );
            }
            for (row_name, row_bg) in [
                ("row caution", mix(p.well, p.caution, 0.05)),
                ("row burn", mix(p.well, p.burn, 0.05)),
                ("row stop", mix(p.well, p.stop, 0.05)),
                ("row selected", mix(p.well, p.accent, 0.06)),
            ] {
                for (txt, c) in [("fg", p.fg), ("bright", p.bright), ("dim", p.dim)] {
                    let r = contrast(c, row_bg);
                    assert!(r >= 4.5, "{name}: {txt} on {row_name}: {r:.2}");
                }
                for (tok, c) in tones.into_iter().chain([("violet", p.violet)]) {
                    let r = contrast(c, row_bg);
                    assert!(
                        r >= 4.5,
                        "{name}: outline badge {tok} on {row_name}: {r:.2}"
                    );
                }
            }
        }
    }

    #[test]
    fn tokens_are_css() {
        let css = css_tokens();
        assert!(css.contains("@define-color ba_panel rgba(30, 32, 36, 0.96);"));
        assert!(css.contains("@define-color ba_rail #181a1e;"));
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
        assert!(ThemeId::Latte.is_light());
        assert!(!ThemeId::Nord.is_light());
        assert_eq!(ThemeId::ALL.len(), 8);
        for (i, id) in ThemeId::ALL.iter().enumerate() {
            assert_eq!(ThemeId::parse(id.as_str()), Some(*id));
            assert!(!id.label().is_empty());
            let expected_next = ThemeId::ALL[(i + 1) % ThemeId::ALL.len()];
            assert_eq!(id.next(), expected_next);
            let encoded = serde_json::to_string(id).unwrap();
            let decoded: ThemeId = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, *id);
        }
        assert_eq!(ThemeId::parse("tokyonight"), Some(ThemeId::TokyoNight));
        assert_eq!(ThemeId::parse("rosepine"), Some(ThemeId::RosePine));
        assert_eq!(ThemeId::parse("wave"), Some(ThemeId::Kanagawa));
        assert_eq!(ThemeId::parse("catppuccin-latte"), Some(ThemeId::Latte));
        assert_eq!(ThemeId::Latte.daypress_name(), "latte");

        let dir = std::env::temp_dir().join(format!("ba-theme-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let json_path =
            write_theme_to_with(&dir, ThemeId::Gruvbox, &crate::config::Config::default()).unwrap();
        assert_eq!(read_theme_file(&json_path), Some(ThemeId::Gruvbox));
        let json_val: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert_eq!(json_val["theme"], "gruvbox");
        assert_eq!(json_val["light"], false);
        assert!(json_val["colors"]["rail"].is_string());
        assert!(json_val["colors"]["burn"].is_string());
        assert_eq!(json_val["colors"]["scrim_subtle"], "rgba(10, 12, 16, 0.26)");
        assert_eq!(json_val["colors"]["scrim_strong"], "rgba(10, 12, 16, 0.48)");
        assert!(json_val["drawer"]["scale"].is_string());
        assert!(json_val["drawer"]["scrim"].is_string());
        assert!(json_val["drawer"]["auto_width"].is_boolean());
        assert!(json_val["drawer"]["panel_alpha"].is_number());
        let css = std::fs::read_to_string(dir.join("palette.css")).unwrap();
        assert!(css.contains("@define-color ba_panel rgba(34, 32, 31, 0.97);"));

        let custom_cfg = crate::config::Config {
            scale: crate::config::Scale::Comfort,
            auto_width: true,
            scrim: crate::config::ScrimMode::Subtle,
            scrim_darkness: None,
            scrim_blur: None,
            panel_alpha: 0.96,
            idle_exit_secs: None,
        };
        let custom_json: serde_json::Value = serde_json::from_str(
            &Palette::for_theme(ThemeId::Paper).to_theme_json_with(&custom_cfg),
        )
        .unwrap();
        assert_eq!(custom_json["drawer"]["scale"], "comfort");
        assert_eq!(custom_json["drawer"]["scale_factor"], 1.15);
        assert_eq!(custom_json["drawer"]["scrim"], "subtle");
        assert_eq!(custom_json["drawer"]["scrim_enabled"], true);
        assert_eq!(custom_json["drawer"]["scrim_darkness"], 0.14);
        assert_eq!(custom_json["drawer"]["scrim_blur"], 0.5);
        assert_eq!(custom_json["drawer"]["panel_alpha"], 0.96);
        assert_eq!(
            custom_json["colors"]["scrim_strong"],
            "rgba(27, 24, 20, 0.28)"
        );

        let slider_cfg = crate::config::Config {
            scrim: crate::config::ScrimMode::Strong,
            scrim_darkness: Some(0.35),
            scrim_blur: Some(0.65),
            ..crate::config::Config::default()
        };
        let nord = Palette::for_theme(ThemeId::Nord);
        let slider_css = nord.override_css_with(&slider_cfg);
        assert!(slider_css.contains("window.drawer.scrim { background: rgba(10, 12, 16, 0.35); }"));
        assert!(
            slider_css.contains(
                "window.drawer.scrim.scrim-strong { background: rgba(10, 12, 16, 0.35); }"
            )
        );
        let slider_json: serde_json::Value =
            serde_json::from_str(&nord.to_theme_json_with(&slider_cfg)).unwrap();
        assert_eq!(
            slider_json["colors"]["scrim_subtle"],
            "rgba(10, 12, 16, 0.35)"
        );
        assert_eq!(
            slider_json["colors"]["scrim_strong"],
            "rgba(10, 12, 16, 0.35)"
        );
        assert_eq!(slider_json["drawer"]["scrim_enabled"], true);
        assert_eq!(slider_json["drawer"]["scrim_darkness"], 0.35);
        assert_eq!(slider_json["drawer"]["scrim_blur"], 0.65);

        let paper_slider = Palette::for_theme(ThemeId::Paper).override_css_with(&slider_cfg);
        assert!(
            paper_slider.contains("window.drawer.scrim { background: rgba(27, 24, 20, 0.35); }")
        );

        write_theme_to_with(&dir, ThemeId::Paper, &crate::config::Config::default()).unwrap();
        let paper_css = std::fs::read_to_string(dir.join("palette.css")).unwrap();
        assert!(paper_css.contains(".panel { box-shadow:"));
        assert!(paper_css.contains("window.drawer.scrim { background: rgba(27, 24, 20, 0.14); }"));
        assert!(
            paper_css.contains(
                "window.drawer.scrim.scrim-strong { background: rgba(27, 24, 20, 0.28); }"
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contrast_is_wcag_s() {
        assert!((contrast((255, 255, 255), (0, 0, 0)) - 21.0).abs() < 0.01);
        assert!((contrast((0x77, 0x77, 0x77), (255, 255, 255)) - 4.48).abs() < 0.01);
    }

    #[test]
    fn theme_header_parses_minimal_and_rejects_invalid() {
        assert_eq!(
            parse_theme_header(r#"{"theme":"gruvbox"}"#),
            Some(ThemeId::Gruvbox)
        );
        assert_eq!(
            parse_theme_header(r##"{"theme":"warm-paper","colors":{"fg":"#111"}}"##),
            Some(ThemeId::Paper)
        );
        assert_eq!(parse_theme_header(r#"{"light":false}"#), None);
        assert_eq!(parse_theme_header(r#"{"theme":null}"#), None);
        assert_eq!(parse_theme_header(r#"{"theme":123}"#), None);
        assert_eq!(parse_theme_header(r#"{"theme":"unknown"}"#), None);
        assert_eq!(parse_theme_header("not json"), None);
    }

    #[test]
    fn compositor_scrim_zeroes_gtk_and_json_tints() {
        let dark = Palette::for_theme(ThemeId::Nord);
        let light = Palette::for_theme(ThemeId::Paper);
        let default_cfg = crate::config::Config::default();
        let custom_cfg = crate::config::Config {
            scrim: crate::config::ScrimMode::Strong,
            scrim_darkness: Some(0.35),
            scrim_blur: Some(0.65),
            ..crate::config::Config::default()
        };

        for (pal, expected_rgba) in [
            (dark, "rgba(10, 12, 16, 0)"),
            (light, "rgba(27, 24, 20, 0)"),
        ] {
            for cfg in [&default_cfg, &custom_cfg] {
                let css = pal.override_css_with_scrim(cfg, true);
                assert!(
                    css.contains(&format!(
                        "window.drawer.scrim {{ background: {expected_rgba}; }}"
                    )),
                    "{css}"
                );
                assert!(
                    css.contains(&format!(
                        "window.drawer.scrim.scrim-strong {{ background: {expected_rgba}; }}"
                    )),
                    "{css}"
                );
                let val: serde_json::Value =
                    serde_json::from_str(&pal.to_theme_json_with_scrim(cfg, true)).unwrap();
                assert_eq!(val["colors"]["scrim_subtle"], expected_rgba);
                assert_eq!(val["colors"]["scrim_strong"], expected_rgba);
                assert_eq!(val["drawer"]["compositor_scrim"], true);
                assert_eq!(
                    val["drawer"]["scrim_darkness"],
                    cfg.effective_scrim_darkness(pal.id.is_light())
                );
            }
        }
    }
}
