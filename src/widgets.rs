//! The small widgets every drawer builds: labels, the header, the tab row,
//! the notice line, the footer, press-to-confirm timing, sparklines and
//! meters. Each drawer used to keep its own copy, and the copies drifted.
//!
//! They carry the classes the base stylesheet ([`look`](crate::look))
//! styles, and draw in the colors CSS gives them, so a theme or a user's
//! `style.css` reaches every drawer at once. Nothing here knows about an app.

use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// A left-aligned label with these CSS classes.
pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    for c in classes {
        l.add_css_class(c);
    }
    l
}

/// A label that wraps at word (or, for long words, character) boundaries.
/// With `lines`, it stops after that many lines and ends in an ellipsis;
/// without, it shows all of the text.
pub fn wrapped(text: &str, classes: &[&str], lines: Option<i32>) -> gtk::Label {
    let l = label(text, classes);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    match lines {
        Some(n) => {
            l.set_lines(n);
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        }
        None => l.set_ellipsize(gtk::pango::EllipsizeMode::None),
    }
    l
}

/// Removes every child of `b`.
pub fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

/// A key drawn as a key cap, for a menu row or a help line.
pub fn key_badge(key: &str) -> gtk::Label {
    let l = label(key, &["badge", "key"]);
    l.set_valign(gtk::Align::Center);
    l
}

/// What a list or page says when it has nothing to show.
pub fn empty(text: &str) -> gtk::Label {
    wrapped(text, &["dim", "empty"], None)
}

/// The state a lamp, chip, sparkline or meter shows. Each is a class of the
/// same name in the base stylesheet, colored from the palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    /// Good, done, healthy.
    Go,
    /// Heads up, busy, waiting.
    Caution,
    /// Active spend, captive portal, warm highlight.
    Burn,
    /// Failed, act now.
    Stop,
    Frost,
    Violet,
    /// Off, or nothing to say.
    #[default]
    Idle,
}

impl Status {
    pub const ALL: [Status; 7] = [
        Status::Go,
        Status::Caution,
        Status::Burn,
        Status::Stop,
        Status::Frost,
        Status::Violet,
        Status::Idle,
    ];

    /// Its CSS class.
    pub fn class(self) -> &'static str {
        match self {
            Status::Go => "go",
            Status::Caution => "caution",
            Status::Burn => "burn",
            Status::Stop => "stop",
            Status::Frost => "frost",
            Status::Violet => "violet",
            Status::Idle => "idle",
        }
    }

    /// Its stroke or mark color from a resolved palette [`Ink`](crate::look::Ink).
    pub fn mark_ink(self, ink: &crate::look::Ink) -> (f64, f64, f64) {
        match self {
            Status::Go => ink.go,
            Status::Caution => ink.caution,
            Status::Burn => ink.burn,
            Status::Stop => ink.stop,
            Status::Frost => ink.frost,
            Status::Violet => ink.violet,
            Status::Idle => ink.idle,
        }
    }
}

/// Gives `w` the class of `s` and takes away the other status classes.
pub fn set_status(w: &impl IsA<gtk::Widget>, s: Status) {
    for other in Status::ALL {
        if other != s {
            w.remove_css_class(other.class());
        }
    }
    w.add_css_class(s.class());
}

/// The top of a drawer: a vector Fresnel lens (or fallback glyph lamp), the
/// app's name over a line about its state, and a chip that names the state.
#[derive(Clone)]
pub struct Header {
    pub root: gtk::Box,
    pub lens: gtk::DrawingArea,
    pub lamp: gtk::Label,
    pub brand: gtk::Label,
    pub sub: gtk::Label,
    pub chip: gtk::Label,
}

impl Header {
    pub fn new(brand: &str) -> Header {
        let lamp = label("\u{25cf}", &["lamp", "idle"]);
        lamp.set_valign(gtk::Align::Center);
        // The chip says the same in words.
        lamp.set_accessible_role(gtk::AccessibleRole::Presentation);
        lamp.set_visible(false);

        let lens = gtk::DrawingArea::new();
        lens.set_content_width(16);
        lens.set_content_height(16);
        lens.set_halign(gtk::Align::Center);
        lens.set_valign(gtk::Align::Center);
        lens.add_css_class("lamp");
        lens.add_css_class("lens");
        lens.add_css_class("idle");
        lens.set_accessible_role(gtk::AccessibleRole::Presentation);

        let lamp_draw = lamp.downgrade();
        lens.set_draw_func(move |area, cr, w, h| {
            let c = lamp_draw
                .upgrade()
                .map(|l| l.color())
                .unwrap_or_else(|| area.color());
            let (r, g, b) = (c.red() as f64, c.green() as f64, c.blue() as f64);
            let cx = w as f64 * 0.5;
            let cy = h as f64 * 0.5;
            cr.set_line_width(1.2);
            cr.set_source_rgba(r, g, b, 0.35);
            cr.arc(cx, cy, 6.6, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.set_source_rgba(r, g, b, 0.68);
            cr.arc(cx, cy, 4.2, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.set_source_rgba(r, g, b, 0.98);
            cr.arc(cx, cy, 2.2, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        });

        // Apps that replace header.lamp with a domain glyph automatically swap
        // out the Fresnel lens so custom icons keep working unchanged.
        let lens_lbl = lens.downgrade();
        lamp.connect_notify_local(Some("label"), move |l, _| {
            if let Some(lens) = lens_lbl.upgrade() {
                let txt = l.text();
                let custom = !txt.is_empty() && txt.as_str() != "\u{25cf}";
                l.set_visible(custom);
                lens.set_visible(!custom);
            }
        });
        let lens_cls = lens.downgrade();
        lamp.connect_notify_local(Some("css-classes"), move |_, _| {
            if let Some(lens) = lens_cls.upgrade() {
                lens.queue_draw();
            }
        });

        let brand = label(brand, &["brand"]);
        let sub = label("", &["sub"]);
        sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
        sub.set_visible(false);
        let who = gtk::Box::new(gtk::Orientation::Vertical, 0);
        who.append(&brand);
        who.append(&sub);
        who.set_hexpand(true);
        who.set_valign(gtk::Align::Center);
        let chip = label("", &["chip", "idle"]);
        chip.set_valign(gtk::Align::Center);
        chip.set_visible(false);
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        root.add_css_class("header");
        root.append(&lens);
        root.append(&lamp);
        root.append(&who);
        root.append(&chip);
        Header {
            root,
            lens,
            lamp,
            brand,
            sub,
            chip,
        }
    }

    /// Shows or hides the built-in vector Fresnel lens (for apps that prepend
    /// a custom Cairo mark).
    pub fn set_lens(&self, visible: bool) {
        self.lens.set_visible(visible);
    }

    /// The line under the name; empty hides it.
    pub fn set_sub(&self, text: &str) {
        self.sub.set_text(text);
        self.sub.set_visible(!text.is_empty());
    }

    /// Colors the lens, lamp and chip, and puts `chip` in the chip. An empty
    /// `chip` hides it.
    pub fn set_tone(&self, status: Status, chip: &str) {
        set_status(&self.lens, status);
        set_status(&self.lamp, status);
        set_status(&self.chip, status);
        self.lens.queue_draw();
        self.chip.set_text(chip);
        self.chip.set_visible(!chip.is_empty());
    }
}

/// One tab's button and what it shows.
struct TabEntry<T> {
    id: T,
    name: String,
    button: gtk::Button,
    count: gtk::Label,
    alert: gtk::Label,
    badge: (Option<u32>, bool),
    shown: bool,
}

impl<T> TabEntry<T> {
    /// What a screen reader says for the tab.
    fn spoken(&self) -> String {
        let mut s = self.name.clone();
        if let Some(n) = self.badge.0 {
            s.push_str(&format!(", {n}"));
        }
        if self.badge.1 {
            s.push_str(", needs attention");
        }
        s
    }

    fn show_badge(&self) {
        let (count, alert) = self.badge;
        self.count
            .set_text(&count.map(|n| n.to_string()).unwrap_or_default());
        self.count.set_visible(count.is_some());
        self.alert.set_visible(alert);
        if alert {
            self.button.add_css_class("alert");
        } else {
            self.button.remove_css_class("alert");
        }
        self.button
            .update_property(&[gtk::accessible::Property::Label(&self.spoken())]);
    }
}

type OnSelected<T> = Rc<dyn Fn(T)>;

struct TabsInner<T> {
    root: gtk::Widget,
    row: gtk::Box,
    scroller: Option<gtk::ScrolledWindow>,
    tabs: RefCell<Vec<TabEntry<T>>>,
    current: Cell<Option<T>>,
    handlers: RefCell<Vec<OnSelected<T>>>,
}

/// The row of tabs under the header. `T` names a tab (an enum, an index).
///
/// A click selects the tab and tells [`connect_selected`](Tabs::connect_selected);
/// [`select`](Tabs::select) only shows it, for an app that switched by other
/// means (a key, a command).
pub struct Tabs<T: Copy + Eq + 'static> {
    inner: Rc<TabsInner<T>>,
}

impl<T: Copy + Eq + 'static> Clone for Tabs<T> {
    fn clone(&self) -> Self {
        Tabs {
            inner: self.inner.clone(),
        }
    }
}

impl<T: Copy + Eq + 'static> Tabs<T> {
    /// `items` are each tab and its name. With `scroll`, more tabs than fit
    /// scroll sideways, by the wheel too, and the selected one scrolls into
    /// view; without, they share the width evenly.
    pub fn new(items: &[(T, &str)], scroll: bool) -> Tabs<T> {
        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(2)
            .accessible_role(gtk::AccessibleRole::TabList)
            .build();
        row.add_css_class("tabs");
        let (root, scroller) = if scroll {
            let sw = gtk::ScrolledWindow::new();
            sw.set_child(Some(&row));
            sw.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
            sw.set_hexpand(true);
            let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            let adj = sw.hadjustment();
            wheel.connect_scroll(move |_, _, dy| {
                adj.set_value(adj.value() + dy * 40.0);
                glib::Propagation::Stop
            });
            sw.add_controller(wheel);
            (sw.clone().upcast::<gtk::Widget>(), Some(sw))
        } else {
            row.set_homogeneous(true);
            (row.clone().upcast::<gtk::Widget>(), None)
        };
        let tabs = Tabs {
            inner: Rc::new(TabsInner {
                root,
                row,
                scroller,
                tabs: RefCell::new(vec![]),
                current: Cell::new(None),
                handlers: RefCell::new(vec![]),
            }),
        };
        tabs.build(items);
        tabs
    }

    /// The widget to put in the panel.
    pub fn widget(&self) -> &gtk::Widget {
        &self.inner.root
    }

    /// Replaces the tabs. Does nothing when they are the same, since a
    /// rebuild would take the button from under a click. A tab that stays
    /// keeps its badge and whether it shows.
    pub fn set_items(&self, items: &[(T, &str)]) {
        let same = {
            let tabs = self.inner.tabs.borrow();
            tabs.len() == items.len()
                && tabs
                    .iter()
                    .zip(items)
                    .all(|(a, (id, name))| a.id == *id && a.name == *name)
        };
        if !same {
            self.build(items);
        }
    }

    fn build(&self, items: &[(T, &str)]) {
        let old = std::mem::take(&mut *self.inner.tabs.borrow_mut());
        clear(&self.inner.row);
        let mut tabs = Vec::with_capacity(items.len());
        for (id, name) in items {
            let kept = old.iter().find(|o| o.id == *id);
            let button = gtk::Button::builder()
                .accessible_role(gtk::AccessibleRole::Tab)
                .focusable(false)
                .focus_on_click(false)
                .build();
            let inside = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            inside.set_halign(gtk::Align::Center);
            inside.append(&gtk::Label::new(Some(name)));
            let count = label("", &["count"]);
            let alert = label("!", &["alert"]);
            inside.append(&count);
            inside.append(&alert);
            button.set_child(Some(&inside));
            let weak = Rc::downgrade(&self.inner);
            let id = *id;
            button.connect_clicked(move |_| {
                if let Some(inner) = weak.upgrade() {
                    Tabs { inner }.clicked(id);
                }
            });
            self.inner.row.append(&button);
            let entry = TabEntry {
                id,
                name: name.to_string(),
                button,
                count,
                alert,
                badge: kept.map(|k| k.badge).unwrap_or_default(),
                shown: kept.is_none_or(|k| k.shown),
            };
            entry.button.set_visible(entry.shown);
            entry.show_badge();
            tabs.push(entry);
        }
        *self.inner.tabs.borrow_mut() = tabs;
        if let Some(t) = self.inner.current.get() {
            self.select(t);
        }
    }

    fn clicked(&self, t: T) {
        self.select(t);
        let handlers: Vec<_> = self.inner.handlers.borrow().clone();
        for h in handlers {
            h(t);
        }
    }

    /// Calls `f` with the tab a click selected.
    pub fn connect_selected(&self, f: impl Fn(T) + 'static) {
        self.inner.handlers.borrow_mut().push(Rc::new(f));
    }

    /// Shows `t` as the selected tab, also to a screen reader, and scrolls it
    /// into view. Does not call the [`connect_selected`](Tabs::connect_selected)
    /// handlers.
    pub fn select(&self, t: T) {
        self.inner.current.set(Some(t));
        for e in self.inner.tabs.borrow().iter() {
            let on = e.id == t;
            if on {
                e.button.add_css_class("active");
            } else {
                e.button.remove_css_class("active");
            }
            e.button
                .update_state(&[gtk::accessible::State::Selected(Some(on))]);
        }
        if self.inner.scroller.is_some() {
            // Once the new widths are laid out.
            let weak = Rc::downgrade(&self.inner);
            glib::timeout_add_local_once(Duration::from_millis(60), move || {
                if let Some(inner) = weak.upgrade() {
                    Tabs { inner }.reveal();
                }
            });
        }
    }

    /// The selected tab.
    pub fn current(&self) -> Option<T> {
        self.inner.current.get()
    }

    fn reveal(&self) {
        let Some(sw) = &self.inner.scroller else {
            return;
        };
        let Some(t) = self.inner.current.get() else {
            return;
        };
        let tabs = self.inner.tabs.borrow();
        let Some(e) = tabs.iter().find(|e| e.id == t) else {
            return;
        };
        if let Some(r) = e.button.compute_bounds(&self.inner.row) {
            let adj = sw.hadjustment();
            let (left, right) = (r.x() as f64, (r.x() + r.width()) as f64);
            adj.set_value(reveal(adj.value(), adj.page_size(), left, right));
        }
    }

    /// A count after the tab's name, and a mark when it needs attention.
    pub fn set_badge(&self, t: T, count: Option<u32>, alert: bool) {
        let mut tabs = self.inner.tabs.borrow_mut();
        if let Some(e) = tabs.iter_mut().find(|e| e.id == t)
            && e.badge != (count, alert)
        {
            e.badge = (count, alert);
            e.show_badge();
        }
    }

    /// Shows or hides a tab. Hidden tabs are skipped by [`step`](Tabs::step)
    /// and [`nth`](Tabs::nth).
    pub fn set_visible(&self, t: T, shown: bool) {
        let mut tabs = self.inner.tabs.borrow_mut();
        if let Some(e) = tabs.iter_mut().find(|e| e.id == t) {
            e.shown = shown;
            e.button.set_visible(shown);
        }
    }

    /// Toggles tighter horizontal tab padding (`compact` class) so more
    /// natural-width tabs fit inside narrow drawers.
    pub fn set_compact(&self, compact: bool) {
        if compact {
            self.inner.row.add_css_class("compact");
        } else {
            self.inner.row.remove_css_class("compact");
        }
    }

    fn visible(&self) -> Vec<T> {
        self.inner
            .tabs
            .borrow()
            .iter()
            .filter(|e| e.shown)
            .map(|e| e.id)
            .collect()
    }

    /// How many tabs show: what `1-9` can reach.
    pub fn count(&self) -> usize {
        self.visible().len()
    }

    /// The tab `by` places from the selected one among those that show,
    /// wrapping at the ends: 1 for Tab, -1 for Shift+Tab.
    pub fn step(&self, by: i32) -> Option<T> {
        step(&self.visible(), self.current(), by)
    }

    /// The `i`th tab that shows, from 0: the tab for key `i + 1`.
    pub fn nth(&self, i: usize) -> Option<T> {
        self.visible().get(i).copied()
    }
}

/// The item `by` places from `current` in `items`, wrapping. From an item
/// not in the list, forward starts at the first and back at the last.
pub fn step<T: Copy + Eq>(items: &[T], current: Option<T>, by: i32) -> Option<T> {
    let n = items.len() as i64;
    if n == 0 {
        return None;
    }
    let at = current.and_then(|c| items.iter().position(|i| *i == c));
    let next = match at {
        Some(p) => (p as i64 + by as i64).rem_euclid(n),
        None if by >= 0 => (by as i64 - 1).max(0).rem_euclid(n),
        None => (n + by as i64).rem_euclid(n),
    };
    Some(items[next as usize])
}

/// Where a scroller showing `page` pixels from `value` should be so that
/// `left..right` is in view, moving as little as it can.
pub fn reveal(value: f64, page: f64, left: f64, right: f64) -> f64 {
    let v = if right > value + page {
        right - page
    } else {
        value
    };
    v.min(left).max(0.0)
}

/// How a passing message reads: news, or something that went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Info,
    Error,
}

/// How long a [`Notice`] flash stays.
pub const FLASH: Duration = Duration::from_secs(4);
/// How long an error flash stays: long enough to read it twice.
pub const FLASH_ERROR: Duration = Duration::from_secs(8);
/// How long a [`Footer`] toast stays.
pub const TOAST: Duration = Duration::from_millis(3200);

impl Tone {
    /// How long a flash in this tone stays by default.
    pub fn lasts(self) -> Duration {
        match self {
            Tone::Info => FLASH,
            Tone::Error => FLASH_ERROR,
        }
    }
}

type Pending = (Duration, Box<dyn FnOnce()>);

/// A timer whose time starts once a widget is on screen, so a message sent
/// to a closed drawer is still there to read when it opens.
#[derive(Default)]
struct Lapse {
    id: RefCell<Option<glib::SourceId>>,
    pending: RefCell<Option<Pending>>,
}

impl Lapse {
    fn new(seen: &impl IsA<gtk::Widget>) -> Rc<Lapse> {
        let l = Rc::new(Lapse::default());
        let weak = Rc::downgrade(&l);
        seen.connect_map(move |_| {
            if let Some(l) = weak.upgrade() {
                l.start_pending();
            }
        });
        l
    }

    fn cancel(&self) {
        if let Some(id) = self.id.borrow_mut().take() {
            id.remove();
        }
        self.pending.borrow_mut().take();
    }

    /// Runs `f` once `lasts` has passed with `seen` on screen, replacing
    /// whatever was waiting.
    fn after(
        self: &Rc<Self>,
        seen: &impl IsA<gtk::Widget>,
        lasts: Duration,
        f: impl FnOnce() + 'static,
    ) {
        self.cancel();
        if seen.is_mapped() {
            self.start(lasts, Box::new(f));
        } else {
            *self.pending.borrow_mut() = Some((lasts, Box::new(f)));
        }
    }

    fn start(self: &Rc<Self>, lasts: Duration, f: Box<dyn FnOnce()>) {
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(lasts, move || {
            // A timer that has fired must not be removed again.
            if let Some(l) = weak.upgrade() {
                l.id.borrow_mut().take();
            }
            f();
        });
        *self.id.borrow_mut() = Some(id);
    }

    fn start_pending(self: &Rc<Self>) {
        if self.id.borrow().is_some() {
            return;
        }
        let pending = self.pending.borrow_mut().take();
        if let Some((lasts, f)) = pending {
            self.start(lasts, f);
        }
    }
}

/// What a notice line shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Said {
    Flash(String, Tone),
    Offline(String),
    Standing(String, Tone),
}

/// The flash while it lasts, else the offline banner, else what stands.
fn said(
    flash: Option<&(String, Tone)>,
    offline: Option<&String>,
    standing: Option<&(String, Tone)>,
) -> Option<Said> {
    if let Some((t, tone)) = flash {
        return Some(Said::Flash(t.clone(), *tone));
    }
    if let Some(t) = offline {
        return Some(Said::Offline(t.clone()));
    }
    standing.map(|(t, tone)| Said::Standing(t.clone(), *tone))
}

#[derive(Default)]
struct NoticeState {
    flash: Option<(String, Tone)>,
    offline: Option<String>,
    standing: Option<(String, Tone)>,
}

struct NoticeInner {
    label: gtk::Label,
    state: RefCell<NoticeState>,
    lapse: Rc<Lapse>,
}

/// One line at the top of the panel for what the drawer has to say: a
/// passing flash (a command's result), a banner while the daemon is away,
/// and something that stays until it is fixed (a broken config). It shows
/// one at a time, in that order, and hides when there is nothing to say.
#[derive(Clone)]
pub struct Notice {
    inner: Rc<NoticeInner>,
}

impl Default for Notice {
    fn default() -> Self {
        Notice::new()
    }
}

impl Notice {
    pub fn new() -> Notice {
        let label = wrapped("", &["notice"], None);
        label.set_visible(false);
        let lapse = Lapse::new(&label);
        Notice {
            inner: Rc::new(NoticeInner {
                label,
                state: RefCell::new(NoticeState::default()),
                lapse,
            }),
        }
    }

    pub fn widget(&self) -> &gtk::Label {
        &self.inner.label
    }

    /// Says `text` for `lasts` (see [`Tone::lasts`]) once the drawer is open,
    /// replacing any flash before it.
    pub fn flash(&self, text: &str, tone: Tone, lasts: Duration) {
        self.inner.state.borrow_mut().flash = Some((text.to_string(), tone));
        self.render();
        let weak = Rc::downgrade(&self.inner);
        self.inner.lapse.after(&self.inner.label, lasts, move || {
            if let Some(n) = Notice::upgrade(&weak) {
                n.end_flash();
            }
        });
    }

    /// Takes the flash away now, as when what it was about has gone.
    pub fn end_flash(&self) {
        self.inner.lapse.cancel();
        self.inner.state.borrow_mut().flash = None;
        self.render();
    }

    /// The banner while what the drawer shows is out of date: the daemon is
    /// not answering. `None` takes it away.
    pub fn set_offline(&self, text: Option<&str>) {
        self.inner.state.borrow_mut().offline = text.map(str::to_string);
        self.render();
    }

    /// Something that stays until it is set to `None`, such as a config
    /// error.
    pub fn set_standing(&self, said: Option<(&str, Tone)>) {
        self.inner.state.borrow_mut().standing = said.map(|(t, tone)| (t.to_string(), tone));
        self.render();
    }

    fn upgrade(weak: &Weak<NoticeInner>) -> Option<Notice> {
        weak.upgrade().map(|inner| Notice { inner })
    }

    fn render(&self) {
        let shown = {
            let s = self.inner.state.borrow();
            said(s.flash.as_ref(), s.offline.as_ref(), s.standing.as_ref())
        };
        let l = &self.inner.label;
        for c in ["notice", "error", "strip", "offline"] {
            l.remove_css_class(c);
        }
        let Some(shown) = shown else {
            l.set_text("");
            l.set_visible(false);
            return;
        };
        let (text, classes): (_, &[&str]) = match &shown {
            Said::Flash(t, Tone::Info) | Said::Standing(t, Tone::Info) => (t, &["notice"]),
            Said::Flash(t, Tone::Error) | Said::Standing(t, Tone::Error) => {
                (t, &["notice", "error"])
            }
            Said::Offline(t) => (t, &["strip", "offline"]),
        };
        for c in classes {
            l.add_css_class(c);
        }
        l.set_text(text);
        l.set_visible(true);
    }
}

/// What the footer shows when no toast has it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FootText {
    Hints(Vec<(String, String)>),
    Text(String),
}

struct FooterInner {
    root: gtk::Box,
    hints: gtk::Box,
    text: gtk::Label,
    shown: RefCell<FootText>,
    toasting: Cell<bool>,
    lapse: Rc<Lapse>,
}

/// The line at the bottom of the panel: the keys that work here, or a
/// sentence, and for a moment a toast that answers what was just done.
#[derive(Clone)]
pub struct Footer {
    inner: Rc<FooterInner>,
}

impl Default for Footer {
    fn default() -> Self {
        Footer::new()
    }
}

impl Footer {
    pub fn new() -> Footer {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("footer");
        let hints = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let text = wrapped("", &[], None);
        text.set_visible(false);
        root.append(&hints);
        root.append(&text);
        let lapse = Lapse::new(&root);
        Footer {
            inner: Rc::new(FooterInner {
                root,
                hints,
                text,
                shown: RefCell::new(FootText::Text(String::new())),
                toasting: Cell::new(false),
                lapse,
            }),
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.inner.root
    }

    /// Lists keys and what they do, as `key what · key what`, each key in a
    /// `key` label. Too long a line ends in an ellipsis rather than widening
    /// the panel.
    pub fn set_hints(&self, hints: &[(&str, &str)]) {
        let new = FootText::Hints(
            hints
                .iter()
                .map(|(k, w)| (k.to_string(), w.to_string()))
                .collect(),
        );
        if *self.inner.shown.borrow() == new {
            return;
        }
        let row = &self.inner.hints;
        clear(row);
        for (i, (k, what)) in hints.iter().enumerate() {
            if i > 0 {
                let sep = label(" \u{b7} ", &["sep"]);
                sep.set_valign(gtk::Align::Center);
                row.append(&sep);
            }
            let key = label(k, &["key"]);
            key.set_valign(gtk::Align::Center);
            row.append(&key);
            let w = label(&format!(" {what}"), &[]);
            w.set_valign(gtk::Align::Center);
            w.set_ellipsize(gtk::pango::EllipsizeMode::End);
            row.append(&w);
        }
        row.update_property(&[gtk::accessible::Property::Label(&crate::keys::hints(hints))]);
        *self.inner.shown.borrow_mut() = new;
        self.render();
    }

    /// A sentence instead of hints, wrapped.
    pub fn set_text(&self, text: &str) {
        *self.inner.shown.borrow_mut() = FootText::Text(text.to_string());
        self.render();
    }

    /// Takes the footer over with `text` for `lasts` (see [`TOAST`]) once the
    /// drawer is open, then puts back what was there.
    pub fn toast(&self, text: &str, tone: Tone, lasts: Duration) {
        let i = &self.inner;
        i.toasting.set(true);
        i.text.add_css_class("toast");
        if tone == Tone::Error {
            i.text.add_css_class("error");
        } else {
            i.text.remove_css_class("error");
        }
        i.text.set_text(text);
        i.hints.set_visible(false);
        i.text.set_visible(true);
        let weak = Rc::downgrade(&self.inner);
        i.lapse.after(&i.root, lasts, move || {
            if let Some(inner) = weak.upgrade() {
                Footer { inner }.end_toast();
            }
        });
    }

    /// Ends a toast now.
    pub fn end_toast(&self) {
        self.inner.lapse.cancel();
        self.inner.toasting.set(false);
        self.render();
    }

    fn render(&self) {
        let i = &self.inner;
        if i.toasting.get() {
            return;
        }
        i.text.remove_css_class("toast");
        i.text.remove_css_class("error");
        match &*i.shown.borrow() {
            FootText::Hints(_) => {
                i.text.set_visible(false);
                i.hints.set_visible(true);
            }
            FootText::Text(t) => {
                i.hints.set_visible(false);
                i.text.set_text(t);
                i.text.set_visible(true);
            }
        }
    }
}

/// How long a freshly rendered stateful action button ignores clicks.
pub const GUARD: Duration = Duration::from_millis(400);

/// Anti-misclick guard for stateful primary buttons: ignores presses until
/// `wait` has passed since [`Guard::arm`], so the second click of a fast
/// double-click cannot activate a button that just appeared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guard {
    wait: Duration,
    armed_at: Option<Instant>,
}

impl Default for Guard {
    fn default() -> Self {
        Guard::new(GUARD)
    }
}

impl Guard {
    pub fn new(wait: Duration) -> Guard {
        Guard {
            wait,
            armed_at: None,
        }
    }

    /// Marks the control as freshly shown at `now`.
    pub fn arm(&mut self, now: Instant) {
        self.armed_at = Some(now);
    }

    /// Clears the guard immediately.
    pub fn clear(&mut self) {
        self.armed_at = None;
    }

    /// True once `wait` has elapsed since `arm`, or when unarmed.
    pub fn ready(&self, now: Instant) -> bool {
        match self.armed_at {
            None => true,
            Some(at) => now.saturating_duration_since(at) >= self.wait,
        }
    }
}

/// How long a guarded action has to be held.
pub const HOLD: Duration = Duration::from_millis(1200);

/// A hold-to-confirm in progress: the action runs only once it has been
/// held for its whole time, and letting go early cancels it. `K` is what is
/// held: a key code, or nothing for the mouse.
#[derive(Debug, Clone, PartialEq)]
pub struct Hold<K> {
    key: Option<K>,
    started: Instant,
    lasts: Duration,
}

impl<K: PartialEq> Hold<K> {
    pub fn new(key: Option<K>, now: Instant, lasts: Duration) -> Hold<K> {
        Hold {
            key,
            started: now,
            lasts,
        }
    }

    /// 0 to 1.
    pub fn progress(&self, now: Instant) -> f64 {
        if self.lasts.is_zero() {
            return 1.0;
        }
        (now.saturating_duration_since(self.started).as_secs_f64() / self.lasts.as_secs_f64())
            .min(1.0)
    }

    pub fn done(&self, now: Instant) -> bool {
        self.progress(now) >= 1.0
    }

    /// Whether letting this key go ends it. Matched by key code, not by
    /// letter, so Shift going up first does not count.
    pub fn held_by(&self, key: &K) -> bool {
        self.key.as_ref() == Some(key)
    }
}

/// The thin bar that fills while a [`Hold`] runs (`progressbar.hold`).
pub fn hold_bar() -> gtk::ProgressBar {
    let b = gtk::ProgressBar::new();
    b.add_css_class("hold");
    b.set_visible(false);
    b
}

/// How long a first press waits for its second.
pub const AGAIN: Duration = Duration::from_secs(4);

/// Press-twice-to-confirm: the second press of the same thing within the
/// window does it. Pressing something else starts over with that.
#[derive(Debug, Clone, PartialEq)]
pub struct Again {
    within: Duration,
    armed: Option<(String, Instant)>,
}

impl Default for Again {
    fn default() -> Self {
        Again::new(AGAIN)
    }
}

impl Again {
    pub fn new(within: Duration) -> Again {
        Again {
            within,
            armed: None,
        }
    }

    /// True on the press that confirms. False on a first press, which the
    /// app answers by saying what a second one would do.
    pub fn press(&mut self, what: &str, now: Instant) -> bool {
        let armed = self.armed.take();
        if armed
            .is_some_and(|(w, at)| w == what && now.saturating_duration_since(at) <= self.within)
        {
            return true;
        }
        self.armed = Some((what.to_string(), now));
        false
    }

    /// Forgets a first press, as when something else happened in between.
    pub fn reset(&mut self) {
        self.armed = None;
    }

    /// What a second press would confirm, while it still would.
    pub fn armed(&self, now: Instant) -> Option<&str> {
        self.armed
            .as_ref()
            .filter(|(_, at)| now.saturating_duration_since(*at) <= self.within)
            .map(|(w, _)| w.as_str())
    }
}

/// Values and the top of the chart.
#[derive(Debug, Clone, Default)]
struct SparkData {
    values: Vec<f64>,
    max: Option<f64>,
    slots: usize,
}

/// Where each value of a sparkline sits in a `w` by `h` area: oldest left,
/// newest at the right edge, at least `slots` steps apart so a short history
/// grows in from the right. The top is `max`, or the largest value with some
/// headroom.
pub fn spark_points(
    values: &[f64],
    max: Option<f64>,
    slots: usize,
    w: f64,
    h: f64,
) -> Vec<(f64, f64)> {
    let n = values.len();
    if n < 2 {
        return vec![];
    }
    let top = max
        .unwrap_or_else(|| values.iter().copied().fold(0.0, f64::max) * 1.15)
        .max(f64::MIN_POSITIVE);
    let step = w / (n.max(slots) - 1) as f64;
    let x0 = w - step * (n - 1) as f64;
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let y = h - 1.0 - (v / top).clamp(0.0, 1.0) * (h - 3.0);
            (x0 + step * i as f64, y)
        })
        .collect()
}

/// A sparkline: a line with a faint fill and a dot at the newest value,
/// drawn in the widget's CSS `color` (`.spark` and a [`Status`] class).
#[derive(Clone)]
pub struct Spark {
    area: gtk::DrawingArea,
    data: Rc<RefCell<SparkData>>,
}

impl Spark {
    pub fn new(height: i32) -> Spark {
        let area = gtk::DrawingArea::new();
        area.set_content_height(height);
        area.set_hexpand(true);
        area.add_css_class("spark");
        let data = Rc::new(RefCell::new(SparkData::default()));
        let d = data.clone();
        area.set_draw_func(move |a, cr, w, h| {
            let d = d.borrow();
            let (w, h) = (w as f64, h as f64);
            let pts = spark_points(&d.values, d.max, d.slots, w, h);
            let Some(&(lx, ly)) = pts.last() else {
                return;
            };
            let c = a.color();
            let (r, g, b) = (c.red() as f64, c.green() as f64, c.blue() as f64);
            cr.set_source_rgba(r, g, b, 0.08);
            cr.set_line_width(1.0);
            cr.move_to(0.0, h - 0.5);
            cr.line_to(w, h - 0.5);
            let _ = cr.stroke();
            cr.move_to(pts[0].0, h);
            for (x, y) in &pts {
                cr.line_to(*x, *y);
            }
            cr.line_to(lx, h);
            cr.close_path();
            cr.set_source_rgba(r, g, b, 0.16);
            let _ = cr.fill();
            cr.move_to(pts[0].0, pts[0].1);
            for (x, y) in &pts[1..] {
                cr.line_to(*x, *y);
            }
            cr.set_source_rgba(r, g, b, 0.95);
            cr.set_line_width(1.5);
            let _ = cr.stroke();
            cr.arc(lx - 1.5, ly, 2.2, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        });
        Spark { area, data }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    /// The values, oldest first, against `max` (or the largest of them).
    /// Fewer than two draw nothing.
    pub fn set(&self, values: &[f64], max: Option<f64>) {
        {
            let mut d = self.data.borrow_mut();
            d.values.clear();
            d.values.extend_from_slice(values);
            d.max = max;
        }
        self.area.queue_draw();
    }

    /// Room for at least `n` values, so a short history starts at the right
    /// and moves left as it grows instead of stretching across.
    pub fn set_slots(&self, n: usize) {
        self.data.borrow_mut().slots = n;
        self.area.queue_draw();
    }

    pub fn set_status(&self, s: Status) {
        set_status(&self.area, s);
    }
}

/// A bar for how much of something is used, 0 to 1 (`levelbar.meter`).
/// `over` marks it as past its limit.
pub fn meter(fraction: f64, over: bool) -> gtk::LevelBar {
    let bar = gtk::LevelBar::for_interval(0.0, 1.0);
    bar.add_css_class("meter");
    // The colors are the stylesheet's, not GTK's low/high/full.
    bar.remove_offset_value(Some(gtk::LEVEL_BAR_OFFSET_LOW));
    bar.remove_offset_value(Some(gtk::LEVEL_BAR_OFFSET_HIGH));
    bar.remove_offset_value(Some(gtk::LEVEL_BAR_OFFSET_FULL));
    bar.set_valign(gtk::Align::Center);
    set_meter(&bar, fraction, over);
    bar
}

/// Updates a [`meter`].
pub fn set_meter(bar: &gtk::LevelBar, fraction: f64, over: bool) {
    bar.set_value(if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    });
    if over {
        bar.add_css_class("over");
    } else {
        bar.remove_css_class("over");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_wrap_and_start_from_an_end() {
        let tabs = [1, 2, 3];
        assert_eq!(step(&tabs, Some(1), 1), Some(2));
        assert_eq!(step(&tabs, Some(3), 1), Some(1));
        assert_eq!(step(&tabs, Some(1), -1), Some(3));
        assert_eq!(step(&tabs, Some(2), 5), Some(1));
        assert_eq!(step(&tabs, Some(2), 0), Some(2));
        // From a tab that is hidden or gone.
        assert_eq!(step(&tabs, Some(9), 1), Some(1));
        assert_eq!(step(&tabs, None, -1), Some(3));
        assert_eq!(step::<i32>(&[], Some(1), 1), None);
    }

    #[test]
    fn reveal_moves_as_little_as_it_can() {
        assert_eq!(reveal(0.0, 100.0, 10.0, 50.0), 0.0);
        assert_eq!(reveal(0.0, 100.0, 120.0, 180.0), 80.0);
        assert_eq!(reveal(80.0, 100.0, 20.0, 60.0), 20.0);
        // Wider than the page: its start shows.
        assert_eq!(reveal(0.0, 100.0, 120.0, 300.0), 120.0);
    }

    #[test]
    fn a_flash_comes_before_offline_before_what_stands() {
        let f = ("done".to_string(), Tone::Info);
        let o = "away".to_string();
        let s = ("bad config".to_string(), Tone::Error);
        assert_eq!(
            said(Some(&f), Some(&o), Some(&s)),
            Some(Said::Flash("done".into(), Tone::Info))
        );
        assert_eq!(
            said(None, Some(&o), Some(&s)),
            Some(Said::Offline("away".into()))
        );
        assert_eq!(
            said(None, None, Some(&s)),
            Some(Said::Standing("bad config".into(), Tone::Error))
        );
        assert_eq!(said(None, None, None), None);
        assert!(Tone::Error.lasts() > Tone::Info.lasts());
    }

    #[test]
    fn a_guard_blocks_presses_until_elapsed() {
        let t = Instant::now();
        let mut g = Guard::default();
        assert!(g.ready(t));
        g.arm(t);
        assert!(!g.ready(t));
        assert!(!g.ready(t + GUARD - Duration::from_millis(1)));
        assert!(g.ready(t + GUARD));
        g.arm(t + GUARD);
        assert!(!g.ready(t + GUARD));
        g.clear();
        assert!(g.ready(t + GUARD));
    }

    #[test]
    fn a_hold_runs_its_whole_time_and_is_matched_by_key() {
        let t = Instant::now();
        let h = Hold::new(Some(38u32), t, HOLD);
        assert!(h.held_by(&38) && !h.held_by(&39));
        assert_eq!(h.progress(t), 0.0);
        assert!((h.progress(t + HOLD / 2) - 0.5).abs() < 1e-9);
        assert!(!h.done(t + HOLD - Duration::from_millis(1)));
        assert!(h.done(t + HOLD));
        assert_eq!(h.progress(t + HOLD * 3), 1.0);
        let mouse: Hold<u32> = Hold::new(None, t, HOLD);
        assert!(!mouse.held_by(&38));
        assert!(Hold::<u32>::new(None, t, Duration::ZERO).done(t));
    }

    #[test]
    fn the_second_press_of_the_same_thing_confirms() {
        let t = Instant::now();
        let mut a = Again::new(AGAIN);
        assert!(!a.press("vpn", t));
        assert_eq!(a.armed(t), Some("vpn"));
        assert!(a.press("vpn", t + Duration::from_secs(1)));
        // Confirmed, so the next press starts over.
        assert!(!a.press("vpn", t + Duration::from_secs(2)));
        // Too late.
        assert!(!a.press("vpn", t + Duration::from_secs(7)));
        // Something else in between.
        assert!(!a.press("other", t + Duration::from_secs(8)));
        assert!(!a.press("vpn", t + Duration::from_secs(9)));
        a.reset();
        assert!(!a.press("vpn", t + Duration::from_secs(10)));
        assert_eq!(a.armed(t + Duration::from_secs(20)), None);
    }

    #[test]
    fn a_spark_ends_at_the_right_edge_inside_its_area() {
        assert!(spark_points(&[1.0], None, 0, 100.0, 20.0).is_empty());
        let p = spark_points(&[0.0, 5.0, 10.0], Some(10.0), 0, 100.0, 20.0);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].0, 0.0);
        assert_eq!(p[2].0, 100.0);
        assert_eq!(p[0].1, 19.0);
        assert_eq!(p[2].1, 2.0);
        // A short history grows in from the right.
        let p = spark_points(&[1.0, 2.0], None, 30, 290.0, 20.0);
        assert_eq!(p[0].0, 280.0);
        assert_eq!(p[1].0, 290.0);
        // Nothing but zeros, or values past the top, stay inside.
        for (x, y) in spark_points(&[0.0, 0.0, 50.0], Some(10.0), 0, 100.0, 20.0) {
            assert!((0.0..=100.0).contains(&x) && (0.0..=20.0).contains(&y));
        }
        for (_, y) in spark_points(&[0.0, 0.0], None, 0, 100.0, 20.0) {
            assert!(y.is_finite());
        }
    }

    #[test]
    fn status_classes_are_the_palettes() {
        let tokens: Vec<&str> = crate::palette::TOKENS.iter().map(|(n, _)| *n).collect();
        for s in Status::ALL {
            assert!(tokens.contains(&s.class()), "{s:?}");
            assert!(
                crate::look::BASE_CSS.contains(&format!(".chip.{}", s.class())),
                "{s:?} has no chip color"
            );
        }
    }

    /// Runs [`widgets_on_a_display`] in a process of its own. GTK may be
    /// initialized from one thread per process only, and other tests here
    /// (`motion`) initialize it from theirs.
    #[test]
    fn widgets() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "widgets::tests::widgets_on_a_display",
                "--include-ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            // The state of this machine's accessibility bus is not the test's.
            .env("GTK_A11Y", "none")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{text}");
        assert!(
            text.contains("1 passed"),
            "the display test did not run: {text}"
        );
        for needle in [
            "Gtk-WARNING",
            "Gtk-CRITICAL",
            "GLib-GObject-WARNING",
            "GLib-GObject-CRITICAL",
        ] {
            assert!(
                !text.contains(needle),
                "unexpected {needle} during widget tests:\n{text}"
            );
        }
    }

    /// Everything that needs a display, in one test, run by [`widgets`].
    #[test]
    #[ignore = "run in a process of its own by `widgets`"]
    fn widgets_on_a_display() {
        if gtk::is_initialized() && !gtk::is_initialized_main_thread() {
            eprintln!("skipped: GTK belongs to another test's thread");
            return;
        }
        if gtk::init().is_err() {
            assert!(
                std::env::var_os("BAR_ANCHOR_REQUIRE_DISPLAY").is_none(),
                "no display for the widget tests"
            );
            eprintln!("skipped: no display");
            return;
        }

        // The stylesheet these classes rely on parses, including scaled and
        // light-theme overrides.
        let errors = Rc::new(RefCell::new(vec![]));
        let provider = gtk::CssProvider::new();
        let e = errors.clone();
        provider.connect_parsing_error(move |_, section, err| {
            e.borrow_mut().push(format!("{section}: {err}"));
        });
        let comfort = crate::config::Config {
            scale: crate::config::Scale::Comfort,
            panel_alpha: 0.96,
            ..crate::config::Config::default()
        };
        let large = crate::config::Config {
            scale: crate::config::Scale::Large,
            panel_alpha: 1.0,
            ..crate::config::Config::default()
        };
        for css in [
            crate::look::base_css(),
            crate::look::base_css_for(&comfort),
            crate::look::base_css_for(&large),
            crate::palette::Palette::for_theme(crate::palette::ThemeId::Paper).override_css(),
        ] {
            provider.load_from_string(&css);
            assert!(errors.borrow().is_empty(), "{:?}", errors.borrow());
        }

        // Tabs.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        enum T {
            A,
            B,
            C,
        }
        let tabs = Tabs::new(&[(T::A, "a"), (T::B, "b"), (T::C, "c")], false);
        let row = tabs.widget().clone().downcast::<gtk::Box>().unwrap();
        let picked = Rc::new(Cell::new(None));
        let p = picked.clone();
        tabs.connect_selected(move |t| p.set(Some(t)));
        tabs.select(T::B);
        assert_eq!(tabs.current(), Some(T::B));
        assert_eq!(tabs.step(1), Some(T::C));
        tabs.set_visible(T::C, false);
        assert_eq!(tabs.step(1), Some(T::A));
        assert_eq!(tabs.nth(1), Some(T::B));
        assert_eq!(tabs.nth(2), None);
        assert_eq!(tabs.count(), 2);
        let first = row.first_child().unwrap();
        let second = first.next_sibling().unwrap();
        assert!(second.has_css_class("active") && !first.has_css_class("active"));
        first.downcast_ref::<gtk::Button>().unwrap().emit_clicked();
        assert_eq!(picked.get(), Some(T::A));
        assert!(first.has_css_class("active") && !second.has_css_class("active"));
        tabs.set_badge(T::A, Some(3), true);
        assert!(first.has_css_class("alert"));
        // The same items keep their buttons; a change keeps badges.
        tabs.set_items(&[(T::A, "a"), (T::B, "b"), (T::C, "c")]);
        assert_eq!(row.first_child().as_ref(), Some(&first));
        tabs.set_items(&[(T::A, "a"), (T::C, "c")]);
        let first = row.first_child().unwrap();
        assert!(first.has_css_class("alert") && first.has_css_class("active"));
        assert_eq!(tabs.count(), 1);
        let scrolling = Tabs::new(&[(1, "one"), (2, "two")], true);
        assert!(scrolling.widget().is::<gtk::ScrolledWindow>());
        scrolling.set_compact(true);
        let sc_row = scrolling
            .widget()
            .downcast_ref::<gtk::ScrolledWindow>()
            .unwrap()
            .child()
            .unwrap()
            .downcast::<gtk::Viewport>()
            .unwrap()
            .child()
            .unwrap();
        assert!(sc_row.has_css_class("compact"));
        scrolling.set_compact(false);
        assert!(!sc_row.has_css_class("compact"));
        scrolling.select(2);

        // The notice shows the most pressing thing, and hides with nothing.
        let n = Notice::new();
        let l = n.widget();
        assert!(!l.is_visible());
        n.set_standing(Some(("config", Tone::Error)));
        assert_eq!(l.text(), "config");
        assert!(l.has_css_class("error"));
        n.set_offline(Some("away"));
        assert_eq!(l.text(), "away");
        assert!(l.has_css_class("offline") && !l.has_css_class("error"));
        n.flash("done", Tone::Info, FLASH);
        assert_eq!(l.text(), "done");
        assert!(l.has_css_class("notice") && !l.has_css_class("offline"));
        n.end_flash();
        assert_eq!(l.text(), "away");
        n.set_offline(None);
        n.set_standing(None);
        assert!(!l.is_visible());

        // The footer comes back from a toast to what it had.
        let f = Footer::new();
        f.set_hints(&[("1-3", "tabs"), ("Esc", "close")]);
        let hints = f.widget().first_child().unwrap();
        let text = hints.next_sibling().unwrap();
        assert!(hints.is_visible() && !text.is_visible());
        assert!(hints.first_child().unwrap().has_css_class("key"));
        f.toast("Saved", Tone::Error, TOAST);
        assert!(!hints.is_visible() && text.has_css_class("error"));
        f.set_text("a sentence");
        assert!(!hints.is_visible(), "the toast keeps the footer");
        f.end_toast();
        let text = text.downcast::<gtk::Label>().unwrap();
        assert_eq!(text.text(), "a sentence");
        assert!(!text.has_css_class("toast"));

        // The header and the rest.
        let h = Header::new("TANNOY");
        assert!(h.lens.is_visible() && !h.lamp.is_visible());
        h.set_tone(Status::Stop, "failed");
        assert!(h.lens.has_css_class("stop") && !h.lens.has_css_class("idle"));
        assert!(h.lamp.has_css_class("stop") && !h.lamp.has_css_class("idle"));
        assert!(h.chip.has_css_class("stop") && h.chip.is_visible());
        h.set_lens(false);
        assert!(!h.lens.is_visible());
        h.set_lens(true);
        assert!(h.lens.is_visible());
        h.lamp.set_text("X");
        assert!(h.lamp.is_visible() && !h.lens.is_visible());
        h.lamp.set_text("\u{25cf}");
        assert!(!h.lamp.is_visible() && h.lens.is_visible());
        h.set_tone(Status::Burn, "portal");
        assert!(h.lamp.has_css_class("burn") && !h.lamp.has_css_class("stop"));
        assert!(h.chip.has_css_class("burn") && h.chip.is_visible());
        h.set_tone(Status::Go, "");
        assert!(!h.chip.is_visible() && !h.chip.has_css_class("burn"));
        let m = meter(1.4, true);
        assert_eq!(m.value(), 1.0);
        assert!(m.has_css_class("over"));
        set_meter(&m, f64::NAN, false);
        assert_eq!(m.value(), 0.0);
        let s = Spark::new(20);
        s.set(&[1.0, 2.0], None);
        s.set_status(Status::Caution);
        assert!(s.widget().has_css_class("caution"));
        s.set_status(Status::Burn);
        assert!(s.widget().has_css_class("burn") && !s.widget().has_css_class("caution"));
        let w = wrapped("x", &["a"], Some(2));
        assert_eq!(w.lines(), 2);
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        b.append(&label("x", &[]));
        b.append(&empty("Nothing yet."));
        clear(&b);
        assert!(b.first_child().is_none());
        assert!(key_badge("r").has_css_class("key"));

        crate::keys::tests::test_keys_on_display();
        crate::kit::tests::test_kit_on_display();
    }
}
