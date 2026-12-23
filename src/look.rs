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
use std::cell::RefCell;
use std::path::PathBuf;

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
    let f = scale.factor();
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

/// Where overrides for every drawer live.
pub fn shared_style_file() -> Option<PathBuf> {
    crate::config::config_dir().map(|d| d.join("bar-anchor").join("style.css"))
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
    let add = |css: &str, priority: u32| {
        let p = gtk::CssProvider::new();
        p.load_from_string(css);
        gtk::style_context_add_provider_for_display(&display, &p, priority);
    };
    let cfg = crate::config::Config::load();
    sync_scale_classes(window, cfg.scale);
    let base_provider = gtk::CssProvider::new();
    base_provider.load_from_string(&base_css_for(&cfg));
    gtk::style_context_add_provider_for_display(
        &display,
        &base_provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    if !app_css.is_empty() {
        add(app_css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
    }
    // Generated suite theme sits between base/app CSS and user overrides,
    // so switching themes never touches ~/.config/bar-anchor/style.css.
    let mut watched_files: Vec<PathBuf> = vec![];
    let mut overrides: Vec<(gtk::CssProvider, PathBuf)> = vec![];
    if let Some(cfg_path) = crate::config::config_path() {
        if let Some(parent) = cfg_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        watched_files.push(cfg_path);
    }
    if let Some(theme_css) = crate::palette::theme_css_path() {
        if let Some(parent) = theme_css.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let p = gtk::CssProvider::new();
        load_override(&p, &theme_css);
        gtk::style_context_add_provider_for_display(
            &display,
            &p,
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
        let p = gtk::CssProvider::new();
        load_override(&p, f);
        gtk::style_context_add_provider_for_display(
            &display,
            &p,
            gtk::STYLE_PROVIDER_PRIORITY_USER + i as u32,
        );
        watched_files.push(f.clone());
        overrides.push((p, f.clone()));
    }
    let win = window.downgrade();
    let monitors = crate::boot::watch_files(watched_files, move || {
        let cfg = crate::config::Config::load();
        base_provider.load_from_string(&base_css_for(&cfg));
        if let Some(w) = win.upgrade() {
            sync_scale_classes(&w, cfg.scale);
        }
        for (p, f) in &overrides {
            load_override(p, f);
        }
    });
    WATCHES.with(|w| w.borrow_mut().extend(monitors));
}

fn load_override(p: &gtk::CssProvider, f: &std::path::Path) {
    match std::fs::read_to_string(f) {
        Ok(css) => p.load_from_string(&css),
        Err(_) => p.load_from_string(""),
    }
}

/// Active `@ba_*` palette resolved from a widget's live CSS context, for Cairo
/// drawing code that cannot read `@define-color` rules directly.
#[derive(Debug, Clone, Copy)]
pub struct Ink {
    pub panel: (f64, f64, f64),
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
        let fb = crate::palette::active();
        let ctx = w.as_ref().style_context();
        let get = |name: &str, fallback: crate::palette::Rgb| {
            ctx.lookup_color(name)
                .map(|c| (c.red() as f64, c.green() as f64, c.blue() as f64))
                .unwrap_or_else(|| crate::palette::unit(fallback))
        };
        Self {
            panel: get("ba_panel", fb.panel),
            border: get("ba_border", fb.border),
            tile: get("ba_tile", fb.tile),
            tile_hover: get("ba_tile_hover", fb.tile_hover),
            menu: get("ba_menu", fb.menu),
            well: get("ba_well", fb.well),
            track: get("ba_track", fb.track),
            fg: get("ba_fg", fb.fg),
            bright: get("ba_bright", fb.bright),
            dim: get("ba_dim", fb.dim),
            ink: get("ba_ink", fb.ink),
            accent: get("ba_accent", fb.accent),
            go: get("ba_go", fb.go),
            caution: get("ba_caution", fb.caution),
            burn: get("ba_burn", fb.burn),
            stop: get("ba_stop", fb.stop),
            frost: get("ba_frost", fb.frost),
            violet: get("ba_violet", fb.violet),
            idle: get("ba_idle", fb.idle),
            hint: get("ba_hint", fb.hint),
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
    fn overrides_live_under_config() {
        let f = shared_style_file().unwrap();
        assert!(f.ends_with("bar-anchor/style.css"));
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
