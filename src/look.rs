//! The drawers' shared look: [`palette`](crate::palette) as CSS tokens, a base
//! stylesheet for what every drawer has (panel, tabs, tiles, rows, badges,
//! hints, footer, menus, scrollbars), the font, and the user's overrides.
//!
//! An app calls [`install`] once with its own stylesheet, which styles only
//! the app's own widgets and uses the `@ba_` tokens. Overrides load last:
//! `$XDG_STATE_HOME/lamproom/palette.css` (generated active theme),
//! `~/.config/bar-anchor/style.css` for every drawer, then
//! `~/.config/<app>/style.css` for one. All three reload when they change.

use gtk::gdk;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::rc::Rc;

/// The base stylesheet, after the tokens.
pub const BASE_CSS: &str = include_str!("look.css");

thread_local! {
    static FONT: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    static WATCHES: RefCell<Vec<gtk::gio::FileMonitor>> = const { RefCell::new(Vec::new()) };
}

/// Tokens and the base stylesheet, as one string.
pub fn base_css() -> String {
    crate::palette::css_tokens() + BASE_CSS
}

/// Tokens, the base stylesheet, and the suite drawer config overrides (`scale`,
/// `panel_alpha`).
pub fn base_css_for(cfg: &crate::config::Config) -> String {
    base_css() + &cfg.override_css()
}

pub(crate) fn sync_scale_classes(window: &impl IsA<gtk::Window>, scale: crate::config::Scale) {
    let window: &gtk::Window = window.as_ref();
    // A custom scale is worked into the app's own rules (`app_css_for`); the
    // preset classes would set their sizes over it.
    let f = match scale {
        crate::config::Scale::Custom(_) => 1.0,
        preset => preset.factor(),
    };
    if f >= 1.10 {
        window.add_css_class("scale-comfort");
    } else {
        window.remove_css_class("scale-comfort");
    }
    if f >= 1.22 {
        window.add_css_class("scale-large");
    } else {
        window.remove_css_class("scale-large");
    }
}

/// An app's stylesheet at `scale`. Apps size their text in pixels, with rules
/// under `.scale-comfort` and `.scale-large` for the presets; at a custom
/// scale every `font-size` in pixels is multiplied instead.
fn app_css_for(css: &str, scale: crate::config::Scale) -> String {
    let crate::config::Scale::Custom(_) = scale else {
        return css.to_owned();
    };
    let f = scale.factor();
    let mut out = String::with_capacity(css.len() + 64);
    let mut rest = css;
    while let Some(at) = rest.find("font-size:") {
        let (before, tail) = rest.split_at(at + "font-size:".len());
        out.push_str(before);
        let num = tail.trim_start();
        let len = num
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(num.len());
        rest = match num[..len].parse::<f64>() {
            Ok(px) if num[len..].starts_with("px") => {
                out.push_str(&format!(" {:.1}", px * f));
                &num[len..]
            }
            _ => tail,
        };
    }
    out.push_str(rest);
    out
}

/// Where overrides for every drawer live. Honors a non-empty
/// `BAR_ANCHOR_STYLE` override before falling back to
/// `~/.config/bar-anchor/style.css`.
pub fn shared_style_file() -> Option<PathBuf> {
    shared_style_file_from(
        std::env::var_os("BAR_ANCHOR_STYLE"),
        crate::config::config_dir(),
    )
}

fn shared_style_file_from(
    env_override: Option<std::ffi::OsString>,
    config_dir: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(ov) = env_override.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(ov));
    }
    config_dir.map(|d| d.join("bar-anchor").join("style.css"))
}

struct TrackedCss {
    provider: gtk::CssProvider,
    last: Cell<Option<(usize, u64)>>,
}

impl TrackedCss {
    fn new() -> Self {
        Self {
            provider: gtk::CssProvider::new(),
            last: Cell::new(None),
        }
    }

    fn load(&self, css: &str) -> bool {
        let key = css_key(css);
        if self.last.get() == key {
            return false;
        }
        self.provider.load_from_string(css);
        self.last.set(key);
        true
    }
}

fn css_key(css: &str) -> Option<(usize, u64)> {
    if css.is_empty() {
        return None;
    }
    let mut h = DefaultHasher::new();
    css.hash(&mut h);
    Some((css.len(), h.finish()))
}

/// Styles the drawer: marks `window` as a drawer (`window.drawer` and
/// `window.<app>` in CSS) and loads the tokens, the base stylesheet,
/// `app_css`, then the overrides. `app_style_file` is the app's own override
/// file, if it has one (`~/.config/<app>/style.css` by convention).
pub fn install(
    window: &impl IsA<gtk::Window>,
    app: &str,
    app_css: &str,
    app_style_file: Option<PathBuf>,
) {
    let window: &gtk::Window = window.as_ref();
    window.add_css_class("drawer");
    window.add_css_class(app);
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let cfg = crate::config::Config::load();
    sync_scale_classes(window, cfg.scale);
    let base = Rc::new(TrackedCss::new());
    base.load(&base_css_for(&cfg));
    gtk::style_context_add_provider_for_display(
        &display,
        &base.provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let app_rules = Rc::new((TrackedCss::new(), app_css.to_owned()));
    if !app_css.is_empty() {
        app_rules.0.load(&app_css_for(app_css, cfg.scale));
        gtk::style_context_add_provider_for_display(
            &display,
            &app_rules.0.provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
    // Generated suite theme sits between base/app CSS and user overrides,
    // so switching themes never touches ~/.config/bar-anchor/style.css.
    let mut watched_files: Vec<PathBuf> = vec![];
    let mut overrides: Vec<(TrackedCss, PathBuf)> = vec![];
    if let Some(theme_css) = crate::palette::theme_css_path() {
        if let Some(parent) = theme_css.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let p = TrackedCss::new();
        load_override(&p, &theme_css);
        gtk::style_context_add_provider_for_display(
            &display,
            &p.provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2,
        );
        watched_files.push(theme_css.clone());
        overrides.push((p, theme_css));
    }
    // Each user override has its own provider, loaded now (empty when the file
    // is missing) and again whenever the file changes, so an edit shows
    // without restarting the drawer.
    let user_files: Vec<PathBuf> = [shared_style_file(), app_style_file]
        .into_iter()
        .flatten()
        .collect();
    for (i, f) in user_files.iter().enumerate() {
        let p = TrackedCss::new();
        load_override(&p, f);
        gtk::style_context_add_provider_for_display(
            &display,
            &p.provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER + i as u32,
        );
        watched_files.push(f.clone());
        overrides.push((p, f.clone()));
    }
    let overrides = Rc::new(overrides);
    let dirty_cfg = Rc::new(Cell::new(false));
    let dirty_overrides = Rc::new(Cell::new(false));
    {
        let (base, app_rules, overrides, dirty_cfg, dirty_overrides) = (
            base.clone(),
            app_rules.clone(),
            overrides.clone(),
            dirty_cfg.clone(),
            dirty_overrides.clone(),
        );
        window.connect_show(move |w| {
            if dirty_cfg.replace(false) {
                let cfg = crate::config::Config::load();
                base.load(&base_css_for(&cfg));
                app_rules.0.load(&app_css_for(&app_rules.1, cfg.scale));
                sync_scale_classes(w, cfg.scale);
            }
            if dirty_overrides.replace(false) {
                for (p, f) in overrides.iter() {
                    load_override(p, f);
                }
            }
        });
    }
    let win = window.downgrade();
    crate::boot::watch_config(move |cfg| {
        let Some(w) = win.upgrade() else {
            return false;
        };
        if w.is_visible() {
            base.load(&base_css_for(cfg));
            app_rules.0.load(&app_css_for(&app_rules.1, cfg.scale));
            sync_scale_classes(&w, cfg.scale);
        } else {
            dirty_cfg.set(true);
        }
        true
    });
    if !watched_files.is_empty() {
        let win = window.downgrade();
        let monitors = crate::boot::watch_files(watched_files, move || {
            let Some(w) = win.upgrade() else {
                return;
            };
            if w.is_visible() {
                for (p, f) in overrides.iter() {
                    load_override(p, f);
                }
            } else {
                dirty_overrides.set(true);
            }
        });
        WATCHES.with(|w| w.borrow_mut().extend(monitors));
    }
}

fn load_override(p: &TrackedCss, f: &std::path::Path) {
    match std::fs::read_to_string(f) {
        Ok(css) => {
            p.load(&css);
        }
        Err(_) => {
            p.load("");
        }
    }
}

/// Active `@ba_*` palette resolved from a widget's live CSS context, for Cairo
/// drawing code that cannot read `@define-color` rules directly.
#[derive(Debug, Clone, Copy)]
pub struct Ink {
    pub panel: (f64, f64, f64),
    pub rail: (f64, f64, f64),
    pub border: (f64, f64, f64),
    pub tile: (f64, f64, f64),
    pub tile_hover: (f64, f64, f64),
    pub menu: (f64, f64, f64),
    pub well: (f64, f64, f64),
    pub track: (f64, f64, f64),
    pub fg: (f64, f64, f64),
    pub bright: (f64, f64, f64),
    pub dim: (f64, f64, f64),
    pub ink: (f64, f64, f64),
    pub accent: (f64, f64, f64),
    pub go: (f64, f64, f64),
    pub caution: (f64, f64, f64),
    pub burn: (f64, f64, f64),
    pub stop: (f64, f64, f64),
    pub frost: (f64, f64, f64),
    pub violet: (f64, f64, f64),
    pub idle: (f64, f64, f64),
    pub hint: (f64, f64, f64),
}

impl Ink {
    /// Looks up all `@ba_*` tokens on `w`, falling back to `palette::active()`.
    /// GTK 4.10 deprecated color lookups by name, but nothing else reads
    /// `@define-color` overrides from code.
    #[allow(deprecated)]
    pub fn of(w: &impl IsA<gtk::Widget>) -> Self {
        let mut fb: Option<crate::palette::Palette> = None;
        let ctx = w.as_ref().style_context();
        let mut get =
            |name: &str, fallback: fn(&crate::palette::Palette) -> crate::palette::Rgb| {
                ctx.lookup_color(name)
                    .map(|c| (c.red() as f64, c.green() as f64, c.blue() as f64))
                    .unwrap_or_else(|| {
                        let pal = fb.get_or_insert_with(crate::palette::active);
                        crate::palette::unit(fallback(pal))
                    })
            };
        Self {
            panel: get("ba_panel", |p| p.panel),
            rail: get("ba_rail", |p| p.rail),
            border: get("ba_border", |p| p.border),
            tile: get("ba_tile", |p| p.tile),
            tile_hover: get("ba_tile_hover", |p| p.tile_hover),
            menu: get("ba_menu", |p| p.menu),
            well: get("ba_well", |p| p.well),
            track: get("ba_track", |p| p.track),
            fg: get("ba_fg", |p| p.fg),
            bright: get("ba_bright", |p| p.bright),
            dim: get("ba_dim", |p| p.dim),
            ink: get("ba_ink", |p| p.ink),
            accent: get("ba_accent", |p| p.accent),
            go: get("ba_go", |p| p.go),
            caution: get("ba_caution", |p| p.caution),
            burn: get("ba_burn", |p| p.burn),
            stop: get("ba_stop", |p| p.stop),
            frost: get("ba_frost", |p| p.frost),
            violet: get("ba_violet", |p| p.violet),
            idle: get("ba_idle", |p| p.idle),
            hint: get("ba_hint", |p| p.hint),
        }
    }

    /// The color a tone class names (`"go"`, `"caution"`, `"burn"`, `"stop"`, `"violet"`, else `accent`).
    pub fn tone(&self, class: &str) -> (f64, f64, f64) {
        match class {
            "go" => self.go,
            "caution" => self.caution,
            "burn" => self.burn,
            "stop" => self.stop,
            "violet" => self.violet,
            _ => self.accent,
        }
    }
}

/// Sets the drawer's font family from an app setting; `None` leaves the
/// stylesheets' choice. Call it again to change it.
pub fn set_font(family: Option<&str>) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    FONT.with(|slot| {
        let p = slot.borrow_mut().take().unwrap_or_else(|| {
            let p = gtk::CssProvider::new();
            gtk::style_context_add_provider_for_display(
                &display,
                &p,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 3,
            );
            p
        });
        let css = match family.map(|f| f.replace(['"', '\\'], "")) {
            Some(f) if !f.trim().is_empty() => {
                format!(
                    "window.drawer {{ font-family: \"{}\", monospace; }}",
                    f.trim()
                )
            }
            _ => String::new(),
        };
        p.load_from_string(&css);
        *slot.borrow_mut() = Some(p);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_uses_only_tokens_it_defines() {
        let css = base_css();
        let defined: Vec<&str> = crate::palette::TOKENS.iter().map(|(n, _)| *n).collect();
        for word in css.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '@')) {
            if let Some(name) = word.strip_prefix("@ba_") {
                assert!(defined.contains(&name), "@ba_{name} is not a palette token");
            }
        }
    }

    #[test]
    fn a_custom_scale_sizes_the_apps_own_text() {
        use crate::config::Scale;
        let css = ".a { font-size: 10px; }\n.b { font-size:12.5px; margin: 4px; }\n.c { font-size: 0.9em; }";
        assert_eq!(app_css_for(css, Scale::Large), css);
        assert_eq!(
            app_css_for(css, Scale::Custom(1.1)),
            ".a { font-size: 11.0px; }\n.b { font-size: 13.8px; margin: 4px; }\n.c { font-size: 0.9em; }"
        );
    }

    #[test]
    fn overrides_live_under_config() {
        let f = shared_style_file_from(None, Some(PathBuf::from("/tmp/cfg"))).unwrap();
        assert_eq!(f, PathBuf::from("/tmp/cfg/bar-anchor/style.css"));
        let empty =
            shared_style_file_from(Some("".into()), Some(PathBuf::from("/tmp/cfg"))).unwrap();
        assert_eq!(empty, PathBuf::from("/tmp/cfg/bar-anchor/style.css"));
        let custom = shared_style_file_from(
            Some("/tmp/custom-style.css".into()),
            Some(PathBuf::from("/tmp/cfg")),
        )
        .unwrap();
        assert_eq!(custom, PathBuf::from("/tmp/custom-style.css"));
    }

    #[test]
    fn scaled_base_uses_only_defined_tokens() {
        let cfg = crate::config::Config {
            scale: crate::config::Scale::Comfort,
            panel_alpha: 0.96,
            ..crate::config::Config::default()
        };
        let css = base_css_for(&cfg);
        let defined: Vec<&str> = crate::palette::TOKENS.iter().map(|(n, _)| *n).collect();
        for word in css.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '@')) {
            if let Some(name) = word.strip_prefix("@ba_") {
                assert!(defined.contains(&name), "@ba_{name} is not a palette token");
            }
        }
    }
}
