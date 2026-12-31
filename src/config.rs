//! Suite-wide drawer configuration (`~/.config/bar-anchor/config.toml`).
//!
//! Controls the shared typography/layout scale, automatic width scaling for
//! bar-anchored lamps, backdrop scrim intensity, and panel opacity. Changes
//! hot-reload in running GTK drawers through `boot::watch_files`.

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Drawers whose base width is at or below this value scale automatically with
/// [`Scale`] when [`Config::auto_width`] is enabled. Wider boards (Concourse,
/// Timetable) keep their own sizing.
pub const AUTO_WIDTH_MAX: f64 = 700.0;
pub const MAX_SCRIM_DARKNESS: f64 = 0.80;
pub const DEFAULT_SCRIM_BLUR: f64 = 0.50;

const MIN_SCALE: f64 = 0.8;
const MAX_SCALE: f64 = 1.6;
const COMFORT_FACTOR: f64 = 1.15;
const LARGE_FACTOR: f64 = 1.25;
const MIN_ALPHA: f64 = 0.5;

/// Suite-wide backdrop scrim intensity behind an open layer-shell drawer.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ScrimMode {
    Off,
    Subtle,
    #[default]
    Strong,
}

impl ScrimMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Subtle, Self::Strong];

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "false" => Some(Self::Off),
            "subtle" | "light" | "soft" => Some(Self::Subtle),
            "strong" | "on" | "true" | "full" => Some(Self::Strong),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Subtle => "subtle",
            Self::Strong => "strong",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Subtle => "Subtle",
            Self::Strong => "Strong",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }
}

/// Shared font and widget size scale across all bar-anchor drawers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Scale {
    #[default]
    Default,
    Comfort,
    Large,
    Custom(f64),
}

impl Scale {
    pub const PRESETS: [Self; 3] = [Self::Default, Self::Comfort, Self::Large];

    pub fn factor(self) -> f64 {
        match self {
            Self::Default => 1.0,
            Self::Comfort => COMFORT_FACTOR,
            Self::Large => LARGE_FACTOR,
            Self::Custom(v) => v.clamp(MIN_SCALE, MAX_SCALE),
        }
    }

    fn from_factor(v: f64) -> Option<Self> {
        if !v.is_finite() || !(MIN_SCALE..=MAX_SCALE).contains(&v) {
            return None;
        }
        if (v - 1.0).abs() < 1e-3 {
            Some(Self::Default)
        } else if (v - COMFORT_FACTOR).abs() < 1e-3 {
            Some(Self::Comfort)
        } else if (v - LARGE_FACTOR).abs() < 1e-3 {
            Some(Self::Large)
        } else {
            Some(Self::Custom(v))
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "default" | "normal" | "compact" | "1" | "1.0" => Some(Self::Default),
            "comfort" | "medium" | "1.15" => Some(Self::Comfort),
            "large" | "xl" | "1.25" => Some(Self::Large),
            s => s.parse::<f64>().ok().and_then(Self::from_factor),
        }
    }

    pub fn as_str(self) -> String {
        match self {
            Self::Default => "default".to_owned(),
            Self::Comfort => "comfort".to_owned(),
            Self::Large => "large".to_owned(),
            Self::Custom(v) => fmt_num(v.clamp(MIN_SCALE, MAX_SCALE)),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Default => "Default (13px)".to_owned(),
            Self::Comfort => "Comfort (15px)".to_owned(),
            Self::Large => "Large (16px)".to_owned(),
            Self::Custom(v) => format!("Custom ({:.0}%)", v.clamp(MIN_SCALE, MAX_SCALE) * 100.0),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Default => Self::Comfort,
            Self::Comfort => Self::Large,
            Self::Large | Self::Custom(_) => Self::Default,
        }
    }
}

impl Serialize for Scale {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            Self::Default => serializer.serialize_str("default"),
            Self::Comfort => serializer.serialize_str("comfort"),
            Self::Large => serializer.serialize_str("large"),
            Self::Custom(v) => serializer.serialize_f64(v.clamp(MIN_SCALE, MAX_SCALE)),
        }
    }
}

impl<'de> Deserialize<'de> for Scale {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ScaleVisitor;

        impl Visitor<'_> for ScaleVisitor {
            type Value = Scale;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(
                    "a scale preset (\"default\", \"comfort\", \"large\") or a number in 0.8..=1.6",
                )
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Scale::parse(v).ok_or_else(|| {
                    E::custom(format!(
                        "invalid scale {v:?}; expected default, comfort, large, or {MIN_SCALE}..={MAX_SCALE}"
                    ))
                })
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Scale::from_factor(v).ok_or_else(|| {
                    E::custom(format!(
                        "invalid scale {v}; expected a finite number in {MIN_SCALE}..={MAX_SCALE}"
                    ))
                })
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                self.visit_f64(v as f64)
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                self.visit_f64(v as f64)
            }
        }

        deserializer.deserialize_any(ScaleVisitor)
    }
}

/// Computes a drawer's effective width after applying `scale` to `base_width`.
///
/// Only drawers with `base_width <= AUTO_WIDTH_MAX` scale; wider boards stay
/// at their configured width. Results are rounded to even pixels for crisp
/// layout alignment.
pub fn effective_width(base_width: f64, scale: Scale) -> f64 {
    let f = scale.factor();
    if (f - 1.0).abs() < 1e-3 || base_width > AUTO_WIDTH_MAX || !base_width.is_finite() {
        return base_width;
    }
    let scaled = ((base_width * f).round() / 2.0).round() * 2.0;
    if f > 1.0 {
        let floor = ((400.0 * f).round() / 2.0).round() * 2.0;
        scaled.max(floor)
    } else {
        scaled.max(320.0)
    }
}

/// Suite-wide bar-anchor drawer settings stored in `config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub scale: Scale,
    pub auto_width: bool,
    pub scrim: ScrimMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrim_darkness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrim_blur: Option<f64>,
    pub panel_alpha: f64,
    /// Idle exit timeout in seconds for hidden drawers.
    /// `None` uses the app's default, `Some(0)` disables idle exit, and
    /// `Some(n)` exits after `n` seconds hidden.
    #[serde(default)]
    pub idle_exit_secs: Option<u64>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scale: Scale::Default,
            auto_width: true,
            scrim: ScrimMode::Strong,
            scrim_darkness: None,
            scrim_blur: None,
            panel_alpha: 1.0,
            idle_exit_secs: None,
        }
    }
}

pub(crate) fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .or_else(|| {
            std::env::var_os("APPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
}

/// Path to `~/.config/bar-anchor/config.toml` (or `BAR_ANCHOR_CONFIG` in
/// isolated tests).
pub fn config_path() -> Option<PathBuf> {
    if let Some(ov) = std::env::var_os("BAR_ANCHOR_CONFIG").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(ov));
    }
    config_dir().map(|d| d.join("bar-anchor").join("config.toml"))
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| Self::parse(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<PathBuf> {
        let path = config_path()
            .ok_or_else(|| anyhow::anyhow!("cannot determine bar-anchor config path"))?;
        self.save_to(&path)?;
        Ok(path)
    }

    /// Writes `self` atomically as TOML. If `path` is a symlink (e.g. stowed
    /// from dot-files), writes to its resolved target so the symlink stays
    /// intact.
    pub fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        let target = if path.exists() {
            std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        } else {
            path.to_path_buf()
        };
        let parent = target
            .parent()
            .ok_or_else(|| anyhow::anyhow!("path has no parent: {}", target.display()))?;
        std::fs::create_dir_all(parent)?;
        let name = target.file_name().and_then(|n| n.to_str()).unwrap_or("tmp");
        let tmp = parent.join(format!(".{name}.tmp.{}", std::process::id()));
        let text = toml::to_string_pretty(self)?;
        std::fs::write(&tmp, text.as_bytes())?;
        #[cfg(windows)]
        if target.exists() {
            let _ = std::fs::remove_file(&target);
        }
        if let Err(e) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }

    /// Saves `config.toml` and refreshes `$XDG_STATE_HOME/lamproom/theme.json`
    /// and `palette.css` so non-GTK consumers pick up the updated drawer
    /// settings immediately.
    pub fn apply(&self) -> anyhow::Result<PathBuf> {
        let path = self.save()?;
        if let Some(dir) = crate::palette::state_dir() {
            crate::palette::write_theme_to_with_scrim(
                &dir,
                crate::palette::active_theme(),
                self,
                crate::palette::compositor_owns_scrim(),
            )?;
        }
        Ok(path)
    }

    pub fn effective_width(&self, base_width: f64) -> f64 {
        if self.auto_width {
            effective_width(base_width, self.scale)
        } else {
            base_width
        }
    }

    pub fn clamped_panel_alpha(&self) -> f64 {
        if self.panel_alpha.is_finite() {
            self.panel_alpha.clamp(MIN_ALPHA, 1.0)
        } else {
            1.0
        }
    }

    pub fn scrim_enabled(&self) -> bool {
        self.scrim != ScrimMode::Off
    }

    pub fn effective_scrim_darkness(&self, light: bool) -> f64 {
        if let Some(v) = self.scrim_darkness
            && v.is_finite()
        {
            return v.clamp(0.0, MAX_SCRIM_DARKNESS);
        }
        match (self.scrim, light) {
            (ScrimMode::Subtle, true) => 0.14,
            (ScrimMode::Subtle, false) => 0.26,
            (ScrimMode::Strong | ScrimMode::Off, true) => 0.28,
            (ScrimMode::Strong | ScrimMode::Off, false) => 0.48,
        }
    }

    pub fn effective_scrim_blur(&self) -> f64 {
        if let Some(v) = self.scrim_blur
            && v.is_finite()
        {
            return v.clamp(0.0, 1.0);
        }
        DEFAULT_SCRIM_BLUR
    }

    pub fn active_scrim_blur(&self) -> f64 {
        if self.scrim_enabled() {
            self.effective_scrim_blur()
        } else {
            0.0
        }
    }

    /// Resolves `idle_exit_secs` against an app's `default` timeout.
    /// Returns `None` when disabled (`Some(0)` or zero default).
    pub fn effective_idle_exit(&self, default: Duration) -> Option<Duration> {
        match self.idle_exit_secs {
            Some(0) => None,
            Some(n) => Some(Duration::from_secs(n)),
            None if default.is_zero() => None,
            None => Some(default),
        }
    }

    /// CSS rules layered directly after `look.css` at `PRIORITY_APPLICATION`.
    /// Empty when using [`Scale::Default`] and opaque `panel_alpha` (`1.0`).
    pub fn override_css(&self) -> String {
        let mut css = String::new();
        let f = self.scale.factor();
        let s = |px: f64| fmt_num((px * f * 2.0).round() / 2.0);
        let si = |px: f64| (px * f).round() as i32;

        if (f - 1.0).abs() >= 1e-3 {
            let section_weight = if f > 1.0 { " font-weight: bold;" } else { "" };
            css.push_str(&format!(
                "\n/* bar-anchor config scale: {} ({}x) */\n\
                 window.drawer {{ font-size: {}px; }}\n\
                 .panel {{ padding: {}px {}px 0 {}px; }}\n\
                 .title {{ font-size: {}px; }}\n\
                 .section {{ font-size: {}px;{section_weight} }}\n\
                 .header .lamp {{ font-size: {}px; }}\n\
                 .header .brand {{ font-size: {}px; }}\n\
                 .header .sub {{ font-size: {}px; }}\n\
                 .header .chip {{ font-size: {}px; padding: {}px {}px; }}\n\
                 .tabs button {{ font-size: {}px; padding: {}px {}px; }}\n\
                 .tabs.compact button {{ padding: {}px {}px; }}\n\
                 entry.search, window.drawer entry {{ font-size: {}px; min-height: {}px; padding: 0 {}px; }}\n\
                 .tile {{ padding: {}px {}px; border-radius: {}px; }}\n\
                 .tile .name {{ font-size: {}px; }}\n\
                 .tile .sub {{ font-size: {}px; }}\n\
                 .tile .status {{ font-size: {}px; }}\n\
                 .row {{ padding: {}px {}px; }}\n\
                 .hint {{ font-size: {}px; }}\n\
                 .badge {{ font-size: {}px; }}\n\
                 .actions button, button.flat-chip {{ font-size: {}px; padding: {}px {}px; }}\n\
                 .notice {{ font-size: {}px; }}\n\
                 .footer {{ font-size: {}px; padding: {}px 4px {}px 4px; }}\n\
                 .footer .key {{ font-size: {}px; }}\n\
                 .menu .key {{ font-size: {}px; }}\n\
                 label.empty {{ font-size: {}px; }}\n",
                self.scale.as_str(),
                fmt_num(f),
                s(13.0),
                si(12.0),
                si(12.0),
                si(12.0),
                s(14.0),
                s(10.0),
                s(14.0),
                s(12.0),
                s(11.0),
                s(11.0),
                si(2.0),
                si(9.0),
                s(12.2),
                si(4.0),
                si(10.0),
                si(4.0),
                si(7.0),
                s(13.0),
                si(30.0),
                si(10.0),
                si(9.0),
                si(10.0),
                si(11.0),
                s(13.5),
                s(11.0),
                s(11.5),
                si(6.0),
                si(9.0),
                s(10.5),
                s(10.5),
                s(11.5),
                si(2.5),
                si(10.0),
                s(11.0),
                s(11.0),
                si(8.0),
                si(10.0),
                s(10.5),
                s(10.5),
                s(12.0),
            ));
        }

        let alpha = self.clamped_panel_alpha();
        if alpha < 0.999 {
            css.push_str(&format!(
                "\n.panel {{ background: alpha(@ba_menu, {}); }}\n",
                fmt_num(alpha)
            ));
        }

        css
    }
}

fn fmt_num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_existing_behavior_with_strong_scrim_and_opaque_panel() {
        let cfg = Config::default();
        assert_eq!(cfg.scale, Scale::Default);
        assert!(cfg.auto_width);
        assert_eq!(cfg.scrim, ScrimMode::Strong);
        assert_eq!(cfg.panel_alpha, 1.0);
        assert_eq!(cfg.override_css(), "");
    }

    #[test]
    fn parses_presets_numeric_scales_and_clamps_custom() {
        assert_eq!(Scale::parse("default"), Some(Scale::Default));
        assert_eq!(Scale::parse("normal"), Some(Scale::Default));
        assert_eq!(Scale::parse("1"), Some(Scale::Default));
        assert_eq!(Scale::parse("comfort"), Some(Scale::Comfort));
        assert_eq!(Scale::parse("1.15"), Some(Scale::Comfort));
        assert_eq!(Scale::parse("large"), Some(Scale::Large));
        assert_eq!(Scale::parse("xl"), Some(Scale::Large));
        assert_eq!(Scale::parse("1.25"), Some(Scale::Large));
        assert_eq!(Scale::parse("1.2"), Some(Scale::Custom(1.2)));
        assert_eq!(Scale::parse("0.5"), None);
        assert_eq!(Scale::parse("2.0"), None);
        assert_eq!(Scale::parse("NaN"), None);

        assert_eq!(Scale::Custom(0.2).factor(), 0.8);
        assert_eq!(Scale::Custom(3.0).factor(), 1.6);

        let c = Config::parse(
            "scale = \"comfort\"\nauto_width = false\nscrim = \"subtle\"\npanel_alpha = 0.96\n",
        )
        .unwrap();
        assert_eq!(c.scale, Scale::Comfort);
        assert!(!c.auto_width);
        assert_eq!(c.scrim, ScrimMode::Subtle);
        assert_eq!(c.panel_alpha, 0.96);

        let c2 = Config::parse("scale = 1.2\nscrim = \"off\"\n").unwrap();
        assert_eq!(c2.scale, Scale::Custom(1.2));
        assert_eq!(c2.scrim, ScrimMode::Off);
        assert!(Config::parse("scale = 2.5\n").is_err());
        assert!(Config::parse("scale = \"tiny\"\n").is_err());
    }

    #[test]
    fn auto_width_scales_bar_lamps_and_leaves_wide_boards_alone() {
        assert_eq!(effective_width(388.0, Scale::Default), 388.0);
        assert_eq!(effective_width(388.0, Scale::Comfort), 460.0);
        assert_eq!(effective_width(392.0, Scale::Comfort), 460.0);
        assert_eq!(effective_width(400.0, Scale::Comfort), 460.0);
        assert_eq!(effective_width(420.0, Scale::Comfort), 484.0);
        assert_eq!(effective_width(440.0, Scale::Comfort), 506.0);
        assert_eq!(effective_width(460.0, Scale::Comfort), 530.0);
        assert_eq!(effective_width(640.0, Scale::Comfort), 736.0);
        assert_eq!(effective_width(1120.0, Scale::Comfort), 1120.0);
        assert_eq!(effective_width(1536.0, Scale::Comfort), 1536.0);

        assert_eq!(effective_width(400.0, Scale::Large), 500.0);
        assert_eq!(effective_width(400.0, Scale::Custom(0.85)), 340.0);
        assert_eq!(effective_width(340.0, Scale::Custom(0.8)), 320.0);

        let manual = Config {
            scale: Scale::Comfort,
            auto_width: false,
            ..Config::default()
        };
        assert_eq!(manual.effective_width(400.0), 400.0);
    }

    #[test]
    fn override_css_emits_comfort_scale_and_panel_alpha() {
        let cfg = Config {
            scale: Scale::Comfort,
            panel_alpha: 0.96,
            ..Config::default()
        };
        let css = cfg.override_css();
        assert!(css.contains("window.drawer { font-size: 15px; }"), "{css}");
        assert!(
            css.contains(".section { font-size: 11.5px; font-weight: bold; }"),
            "{css}"
        );
        assert!(
            css.contains(".panel { background: alpha(@ba_menu, 0.96); }"),
            "{css}"
        );
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("ba-config-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");

        let cfg = Config {
            scale: Scale::Comfort,
            auto_width: true,
            scrim: ScrimMode::Subtle,
            scrim_darkness: Some(0.35),
            scrim_blur: Some(0.65),
            panel_alpha: 0.94,
            idle_exit_secs: Some(300),
        };
        cfg.save_to(&path).unwrap();
        let loaded = Config::load_from(&path);
        assert_eq!(loaded, cfg);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scrim_sliders_round_trip_clamp_and_preserve_defaults() {
        let base = Config::default();
        assert!(base.scrim_enabled());
        assert_eq!(base.effective_scrim_darkness(false), 0.48);
        assert_eq!(base.effective_scrim_darkness(true), 0.28);
        assert_eq!(base.effective_scrim_blur(), DEFAULT_SCRIM_BLUR);
        assert_eq!(base.active_scrim_blur(), DEFAULT_SCRIM_BLUR);

        let subtle = Config {
            scrim: ScrimMode::Subtle,
            ..Config::default()
        };
        assert_eq!(subtle.effective_scrim_darkness(false), 0.26);
        assert_eq!(subtle.effective_scrim_darkness(true), 0.14);

        let off = Config {
            scrim: ScrimMode::Off,
            scrim_darkness: Some(0.33),
            scrim_blur: Some(0.75),
            ..Config::default()
        };
        assert!(!off.scrim_enabled());
        assert_eq!(off.effective_scrim_darkness(false), 0.33);
        assert_eq!(off.effective_scrim_blur(), 0.75);
        assert_eq!(off.active_scrim_blur(), 0.0);

        let clamped = Config::parse("scrim_darkness = 1.5\nscrim_blur = -0.2\n").unwrap();
        assert_eq!(clamped.effective_scrim_darkness(false), MAX_SCRIM_DARKNESS);
        assert_eq!(clamped.effective_scrim_blur(), 0.0);

        let omitted = Config::parse("scrim = \"strong\"\n").unwrap();
        assert_eq!(omitted.scrim_darkness, None);
        assert_eq!(omitted.scrim_blur, None);
        let serialized = toml::to_string_pretty(&omitted).unwrap();
        assert!(!serialized.contains("scrim_darkness"));
        assert!(!serialized.contains("scrim_blur"));
    }

    #[test]
    fn idle_exit_secs_round_trips_and_resolves() {
        let default = Duration::from_secs(180);

        let none_cfg = Config::default();
        assert_eq!(none_cfg.idle_exit_secs, None);
        assert_eq!(none_cfg.effective_idle_exit(default), Some(default));
        assert_eq!(none_cfg.effective_idle_exit(Duration::ZERO), None);
        let none_toml = toml::to_string_pretty(&none_cfg).unwrap();
        assert_eq!(Config::parse(&none_toml).unwrap().idle_exit_secs, None);
        assert_eq!(Config::parse("").unwrap().idle_exit_secs, None);

        let off_cfg = Config {
            idle_exit_secs: Some(0),
            ..Config::default()
        };
        let off_toml = toml::to_string_pretty(&off_cfg).unwrap();
        let off_loaded = Config::parse(&off_toml).unwrap();
        assert_eq!(off_loaded.idle_exit_secs, Some(0));
        assert_eq!(off_loaded.effective_idle_exit(default), None);

        let custom_cfg = Config {
            idle_exit_secs: Some(45),
            ..Config::default()
        };
        let custom_toml = toml::to_string_pretty(&custom_cfg).unwrap();
        let custom_loaded = Config::parse(&custom_toml).unwrap();
        assert_eq!(custom_loaded.idle_exit_secs, Some(45));
        assert_eq!(
            custom_loaded.effective_idle_exit(default),
            Some(Duration::from_secs(45))
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_preserves_symlink_target() {
        let dir = std::env::temp_dir().join(format!("ba-config-sym-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("real.toml");
        let link = dir.join("config.toml");
        std::fs::write(&target, "scale = \"default\"\n").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let cfg = Config {
            scale: Scale::Large,
            ..Config::default()
        };
        cfg.save_to(&link).unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(Config::load_from(&target), cfg);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
