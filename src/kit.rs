//! Reusable Lamproom drawer kit (`k-*` classes over `@ba_*` tokens and
//! [`Ink`]).
//!
//! Covers horizontal-first wrapping (`WrapBox`), structured cards, pill badges,
//! bounded diagnostic rows with wrapped detail lines, key/value grids, two-line
//! list rows, aligned tables, scroll cues, confirmation-only switches, hybrid
//! Pango-over-Cairo flow diagrams, and shared display audit helpers.

use crate::look::Ink;
use crate::widgets::{self, Status};
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

mod wrap_imp {
    use super::*;

    #[derive(Default)]
    pub struct WrapLayout {
        pub col_gap: Cell<i32>,
        pub row_gap: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WrapLayout {
        const NAME: &'static str = "BarAnchorWrapLayout";
        type Type = super::WrapLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for WrapLayout {}

    impl LayoutManagerImpl for WrapLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let col_gap = self.col_gap.get();
            let row_gap = self.row_gap.get();
            let mut max_child_w = 0;
            let mut sum_w = 0;
            let mut items = vec![];
            let mut child = widget.first_child();
            while let Some(c) = child {
                if c.should_layout() {
                    let (min_w, nat_w, _, _) = c.measure(gtk::Orientation::Horizontal, -1);
                    let w = nat_w.max(min_w);
                    max_child_w = max_child_w.max(min_w);
                    sum_w += w;
                    items.push((c.clone(), min_w, w));
                }
                child = c.next_sibling();
            }
            if items.is_empty() {
                return (0, 0, -1, -1);
            }
            let nat_total_w = sum_w + col_gap * (items.len() as i32 - 1);
            if orientation == gtk::Orientation::Horizontal {
                return (max_child_w, nat_total_w, -1, -1);
            }
            let avail = if for_size < 0 { nat_total_w } else { for_size };
            let mut x = 0;
            let mut line_h = 0;
            let mut total_h = 0;
            for (i, (c, min_w, w)) in items.into_iter().enumerate() {
                let cw = w.min(avail.max(min_w));
                let h_for = if for_size >= 0 { cw } else { -1 };
                let (min_h, nat_h, _, _) = c.measure(gtk::Orientation::Vertical, h_for);
                let h = nat_h.max(min_h);
                if i > 0 && x + col_gap + cw > avail {
                    total_h += line_h + row_gap;
                    x = cw;
                    line_h = h;
                } else {
                    if i > 0 {
                        x += col_gap;
                    }
                    x += cw;
                    line_h = line_h.max(h);
                }
            }
            total_h += line_h;
            (total_h, total_h, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, _height: i32, _baseline: i32) {
            let col_gap = self.col_gap.get();
            let row_gap = self.row_gap.get();
            let avail = width.max(1);
            let mut items = vec![];
            let mut child = widget.first_child();
            while let Some(c) = child {
                if c.should_layout() {
                    let (min_w, nat_w, _, _) = c.measure(gtk::Orientation::Horizontal, -1);
                    let cw = nat_w.max(min_w).min(avail.max(min_w));
                    let (min_h, nat_h, _, _) = c.measure(gtk::Orientation::Vertical, cw);
                    items.push((c.clone(), cw, nat_h.max(min_h)));
                }
                child = c.next_sibling();
            }
            type WrapItem = (gtk::Widget, i32, i32);
            let mut rows: Vec<(i32, Vec<WrapItem>)> = vec![];
            let mut x = 0;
            let mut row_h = 0;
            let mut cur: Vec<WrapItem> = vec![];
            for (c, cw, ch) in items {
                if !cur.is_empty() && x + col_gap + cw > avail {
                    rows.push((row_h, cur));
                    cur = vec![(c, cw, ch)];
                    x = cw;
                    row_h = ch;
                } else {
                    if !cur.is_empty() {
                        x += col_gap;
                    }
                    x += cw;
                    row_h = row_h.max(ch);
                    cur.push((c, cw, ch));
                }
            }
            if !cur.is_empty() {
                rows.push((row_h, cur));
            }
            let mut y = 0;
            for (rh, row) in rows {
                let mut rx = 0;
                for (c, cw, ch) in row {
                    let cy = y + (rh - ch) / 2;
                    let alloc = gtk::Allocation::new(rx, cy, cw, ch);
                    c.size_allocate(&alloc, -1);
                    rx += cw + col_gap;
                }
                y += rh + row_gap;
            }
        }
    }

    #[derive(Default)]
    pub struct WrapBox;

    #[glib::object_subclass]
    impl ObjectSubclass for WrapBox {
        const NAME: &'static str = "BarAnchorWrapBox";
        type Type = super::WrapBox;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for WrapBox {
        fn dispose(&self) {
            while let Some(c) = self.obj().first_child() {
                c.unparent();
            }
        }
    }

    impl WidgetImpl for WrapBox {}
}

glib::wrapper! {
    /// Horizontal-first wrapping layout manager that measures child widths
    /// before vertical wrapping heights so GTK logs no size-mode warnings.
    pub struct WrapLayout(ObjectSubclass<wrap_imp::WrapLayout>)
        @extends gtk::LayoutManager;
}

impl WrapLayout {
    /// Creates a wrapping layout with horizontal `col_gap` and vertical `row_gap`,
    /// clamped to non-negative values so GTK minimum sizes never exceed natural sizes.
    pub fn new(col_gap: i32, row_gap: i32) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().col_gap.set(col_gap.max(0));
        obj.imp().row_gap.set(row_gap.max(0));
        obj
    }
}

glib::wrapper! {
    /// Tight flow-wrapping container that packs items left-to-right at their
    /// natural widths without `FlowBox` column alignment gaps.
    pub struct WrapBox(ObjectSubclass<wrap_imp::WrapBox>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl WrapBox {
    /// Creates a wrapping container with horizontal `col_gap` and vertical `row_gap`.
    pub fn new(col_gap: i32, row_gap: i32) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_layout_manager(Some(WrapLayout::new(col_gap, row_gap)));
        obj
    }

    /// Adds `child` to this container.
    pub fn append(&self, child: &impl IsA<gtk::Widget>) {
        child.set_parent(self);
    }

    /// Removes and unparents every child from this container.
    pub fn clear(&self) {
        while let Some(c) = self.first_child() {
            c.unparent();
        }
    }
}

/// Kit CSS class for a semantic [`Status`], or neutral plain text for `None`.
pub fn tone_class(tone: Option<Status>) -> &'static str {
    match tone {
        Some(Status::Go) => "k-go",
        Some(Status::Caution) => "k-caution",
        Some(Status::Burn) => "k-burn",
        Some(Status::Stop) => "k-stop",
        Some(Status::Frost) => "k-frost",
        Some(Status::Violet) => "k-violet",
        Some(Status::Idle) => "k-idle",
        None => "k-plain",
    }
}

/// Stroke or mark color from live CSS [`Ink`], falling back to `ink.fg` for `None`.
pub fn tone_ink(tone: Option<Status>, ink: &Ink) -> (f64, f64, f64) {
    match tone {
        Some(s) => s.mark_ink(ink),
        None => ink.fg,
    }
}

/// Visual emphasis level for cards, preventing healthy secondary cards from
/// competing with hero or trouble cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Emphasis {
    /// Quiet card on `@ba_tile` with neutral subtle border.
    Quiet,
    /// Highlighted card with a stronger semantic border.
    Outline,
    /// Trouble or attention card with semantic border plus subtle tint.
    Tint,
    /// Active inline form or selected item (`@ba_accent` border and tint).
    Selected,
}

/// A left-aligned label that ellipsizes by default so long strings never widen
/// the drawer past its configured width.
pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = widgets::label(text, classes);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    l
}

/// A label with an explicit ellipsize mode and full-text tooltip.
pub fn ellipsized(text: &str, classes: &[&str], mode: gtk::pango::EllipsizeMode) -> gtk::Label {
    let l = widgets::label(text, classes);
    l.set_ellipsize(mode);
    l.set_tooltip_text(Some(text));
    l
}

/// Wrapped text with no forced line cap.
pub fn wrapped(text: &str, classes: &[&str]) -> gtk::Label {
    widgets::wrapped(text, classes, None)
}

/// A structured card container using `k-card`, emphasis, and optional tone.
pub fn card(tone: Option<Status>, emphasis: Emphasis) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    b.add_css_class("k-card");
    match emphasis {
        Emphasis::Quiet => b.add_css_class("k-quiet"),
        Emphasis::Outline => b.add_css_class("k-outline"),
        Emphasis::Tint => b.add_css_class("k-tint"),
        Emphasis::Selected => b.add_css_class("k-selected"),
    }
    if let Some(t) = tone {
        b.add_css_class(tone_class(Some(t)));
    }
    b
}

/// Card section heading: ellipsized kicker left (never widens the panel) and
/// an optional right-aligned widget (pill badge, live ticker, action).
pub fn heading(left: &str, right: Option<&gtk::Widget>, tone: Option<Status>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.add_css_class("k-head");
    let mut cls = vec!["k-label"];
    if tone.is_some() {
        cls.push(tone_class(tone));
    }
    let l = ellipsized(left, &cls, gtk::pango::EllipsizeMode::End);
    l.set_hexpand(true);
    l.set_valign(gtk::Align::Center);
    row.append(&l);
    if let Some(r) = right {
        r.set_hexpand(false);
        r.set_halign(gtk::Align::End);
        r.set_valign(gtk::Align::Center);
        row.append(r);
    }
    row
}

/// Compact pill badge with semantic border and subtle fill (`None` for neutral plain).
pub fn badge(text: &str, tone: Option<Status>) -> gtk::Label {
    let l = widgets::label(text, &["k-badge", tone_class(tone)]);
    l.set_xalign(0.5);
    l.set_valign(gtk::Align::Center);
    l.set_ellipsize(gtk::pango::EllipsizeMode::None);
    l
}

/// Tight wrapping strip of badges or compact chips without `FlowBox` column gaps.
pub fn badge_row(items: impl IntoIterator<Item = gtk::Widget>) -> WrapBox {
    let wb = WrapBox::new(5, 4);
    wb.add_css_class("k-badge-row");
    wb.set_halign(gtk::Align::Start);
    for w in items {
        w.set_halign(gtk::Align::Start);
        wb.append(&w);
    }
    wb
}

/// Subtle uppercase group divider inside a card.
pub fn section_kicker(text: &str) -> gtk::Label {
    let l = label(text, &["k-kicker"]);
    l.set_margin_top(4);
    l
}

/// Status mark for diagnostic and check rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Check passed.
    Ok,
    /// Check needs attention.
    Warn,
    /// Check failed.
    Fail,
    /// Neutral informational note.
    Note,
}

impl Mark {
    fn glyph(self) -> &'static str {
        match self {
            Mark::Ok => "\u{2713}",
            Mark::Warn => "!",
            Mark::Fail => "\u{2717}",
            Mark::Note => "\u{25cf}",
        }
    }

    fn status(self) -> Status {
        match self {
            Mark::Ok => Status::Go,
            Mark::Warn => Status::Caution,
            Mark::Fail => Status::Stop,
            Mark::Note => Status::Idle,
        }
    }

    fn spoken(self) -> &'static str {
        match self {
            Mark::Ok => "ok",
            Mark::Warn => "warning",
            Mark::Fail => "failed",
            Mark::Note => "note",
        }
    }
}

/// Diagnostic row: colored mark glyph with accessible name, middle-ellipsized
/// primary text with tooltip, and bounded right-aligned tabular metric.
pub fn mark_row(mark: Mark, text: &str, right: &str, right_tone: Option<Status>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 7);
    row.add_css_class("k-mark-row");
    let m = widgets::label(mark.glyph(), &["k-mark", tone_class(Some(mark.status()))]);
    m.set_xalign(0.5);
    m.set_valign(gtk::Align::Center);
    m.update_property(&[gtk::accessible::Property::Label(mark.spoken())]);
    row.append(&m);

    let t = ellipsized(text, &["k-mark-text"], gtk::pango::EllipsizeMode::Middle);
    t.set_hexpand(true);
    t.set_valign(gtk::Align::Center);
    row.append(&t);

    if !right.is_empty() {
        let mut cls = vec!["k-mark-val", "num"];
        if let Some(rt) = right_tone {
            cls.push(tone_class(Some(rt)));
        } else {
            cls.push("dim");
        }
        let r = ellipsized(right, &cls, gtk::pango::EllipsizeMode::End);
        r.set_max_width_chars(18);
        r.set_xalign(1.0);
        r.set_valign(gtk::Align::Center);
        row.append(&r);
    }
    row
}

/// Diagnostic row with an optional indented wrapped detail line underneath, so
/// long errors never widen the panel.
pub fn mark_row_detail(
    mark: Mark,
    text: &str,
    right: &str,
    right_tone: Option<Status>,
    detail: Option<&str>,
) -> gtk::Box {
    let Some(detail) = detail.filter(|d| !d.is_empty()) else {
        return mark_row(mark, text, right, right_tone);
    };
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 2);
    outer.append(&mark_row(mark, text, right, right_tone));
    let tone = right_tone.unwrap_or_else(|| mark.status());
    let cls = match tone {
        Status::Idle => vec!["k-detail", "dim"],
        s => vec!["k-detail", tone_class(Some(s))],
    };
    let dl = wrapped(detail, &cls);
    dl.set_margin_start(21);
    outer.append(&dl);
    outer
}

/// Two-column key/value grid with tabular right-aligned values.
pub fn kv<K: AsRef<str>, V: AsRef<str>>(rows: &[(K, V, Option<Status>)]) -> gtk::Grid {
    let grid = gtk::Grid::new();
    grid.add_css_class("k-kv");
    grid.set_row_spacing(4);
    grid.set_column_spacing(10);
    for (i, (k, v, tone)) in rows.iter().enumerate() {
        let kl = label(k.as_ref(), &["k-kv-k"]);
        kl.set_xalign(0.0);
        kl.set_valign(gtk::Align::Center);
        grid.attach(&kl, 0, i as i32, 1, 1);

        let mut cls = vec!["k-kv-v", "num"];
        if tone.is_some() {
            cls.push(tone_class(*tone));
        }
        let vl = ellipsized(v.as_ref(), &cls, gtk::pango::EllipsizeMode::End);
        vl.set_xalign(1.0);
        vl.set_hexpand(true);
        vl.set_valign(gtk::Align::Center);
        grid.attach(&vl, 1, i as i32, 1, 1);
    }
    grid
}

/// Two-line structured list row (`k-row`):
/// - Line 1: optional lead widget, ellipsized title, tabular value, and
///   size-grouped primary action.
/// - Line 2: wrapping badge strip plus optional secondary action on the right.
#[allow(clippy::too_many_arguments)]
pub fn list_row(
    lead: Option<&gtk::Widget>,
    title: &str,
    right_top: &str,
    badges: Vec<gtk::Widget>,
    action_top: Option<&gtk::Widget>,
    action_bottom: Option<&gtk::Widget>,
    tone: Option<Status>,
    action_group: Option<&gtk::SizeGroup>,
) -> gtk::Box {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 5);
    outer.add_css_class("k-row");
    if let Some(t) = tone {
        outer.add_css_class(tone_class(Some(t)));
    }

    let top = gtk::Box::new(gtk::Orientation::Horizontal, 7);
    if let Some(l) = lead {
        l.set_valign(gtk::Align::Center);
        top.append(l);
    }
    let name = ellipsized(title, &["k-row-title"], gtk::pango::EllipsizeMode::End);
    name.set_hexpand(true);
    name.set_valign(gtk::Align::Center);
    top.append(&name);

    if !right_top.is_empty() {
        let val = ellipsized(
            right_top,
            &["k-row-val", "dim", "num"],
            gtk::pango::EllipsizeMode::End,
        );
        val.set_max_width_chars(18);
        val.set_xalign(1.0);
        val.set_valign(gtk::Align::Center);
        top.append(&val);
    }
    if let Some(act) = action_top {
        act.set_valign(gtk::Align::Center);
        if let Some(g) = action_group {
            g.add_widget(act);
        }
        top.append(act);
    }
    outer.append(&top);

    if !badges.is_empty() || action_bottom.is_some() {
        let bot = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let br = badge_row(badges);
        br.set_hexpand(true);
        br.set_valign(gtk::Align::Center);
        bot.append(&br);
        if let Some(act) = action_bottom {
            act.set_valign(gtk::Align::Center);
            bot.append(act);
        }
        outer.append(&bot);
    }
    outer
}

/// Handle for syncing a confirmation-only [`switch_row`] from daemon snapshots.
#[derive(Clone)]
pub struct SwitchHandle {
    switch: gtk::Switch,
    guard: Rc<Cell<bool>>,
}

impl SwitchHandle {
    /// Creates a confirmation-only `gtk::Switch` whose visual knob stays at
    /// its confirmed `state` until the caller invokes [`SwitchHandle::sync`].
    pub fn new(
        name: &str,
        accessible_label: &str,
        active: bool,
        sensitive: bool,
        on_toggle: impl Fn(bool) + 'static,
    ) -> SwitchHandle {
        let sw = gtk::Switch::new();
        if !name.is_empty() {
            sw.set_widget_name(name);
        }
        sw.set_focus_on_click(false);
        sw.set_valign(gtk::Align::Center);
        sw.set_active(active);
        sw.set_state(active);
        sw.set_sensitive(sensitive);
        if !accessible_label.is_empty() {
            sw.update_property(&[gtk::accessible::Property::Label(accessible_label)]);
        }
        let guard = Rc::new(Cell::new(false));
        let upd = guard.clone();
        sw.connect_state_set(move |sw, want| {
            if upd.get() {
                return gtk::glib::Propagation::Proceed;
            }
            on_toggle(want);
            let prev = upd.replace(true);
            sw.set_active(sw.state());
            upd.set(prev);
            gtk::glib::Propagation::Stop
        });
        SwitchHandle { switch: sw, guard }
    }

    /// Updates the switch to reflect confirmed state without triggering `on_toggle`.
    pub fn sync(&self, active: bool, sensitive: bool) {
        let prev = self.guard.replace(true);
        self.switch.set_active(active);
        self.switch.set_state(active);
        self.switch.set_sensitive(sensitive);
        self.guard.set(prev);
    }

    /// The underlying `gtk::Switch` widget.
    pub fn switch(&self) -> &gtk::Switch {
        &self.switch
    }

    /// The currently confirmed switch state.
    pub fn state(&self) -> bool {
        self.switch.state()
    }
}

/// Confirmation-only labeled GTK switch (`k-switch-row`).
///
/// The visual knob remains at its confirmed `state` until the caller invokes
/// [`SwitchHandle::sync`] after a snapshot confirms the change.
pub fn switch_row(
    name: &str,
    title: &str,
    subtitle: Option<&str>,
    active: bool,
    sensitive: bool,
    on_toggle: impl Fn(bool) + 'static,
) -> (gtk::Box, SwitchHandle) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("k-switch-row");

    let text_col = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    text_col.set_hexpand(true);
    text_col.set_valign(gtk::Align::Center);
    let t = ellipsized(title, &["bright"], gtk::pango::EllipsizeMode::End);
    text_col.append(&t);
    if let Some(sub) = subtitle.filter(|s| !s.is_empty()) {
        let s = ellipsized(sub, &["dim", "k-sub"], gtk::pango::EllipsizeMode::End);
        text_col.append(&s);
    }
    row.append(&text_col);

    let handle = SwitchHandle::new(name, title, active, sensitive, on_toggle);
    row.append(handle.switch());
    (row, handle)
}

/// Scrolled body wrapped in an `Overlay` with a bottom scroll cue that appears
/// only while more content sits below the viewport.
pub fn scroll_body(content: &impl IsA<gtk::Widget>) -> (gtk::Overlay, gtk::ScrolledWindow) {
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroll.set_propagate_natural_height(true);
    scroll.set_child(Some(content.as_ref()));

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&scroll));

    let cue = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    cue.add_css_class("k-scroll-cue");
    cue.set_halign(gtk::Align::Fill);
    cue.set_valign(gtk::Align::End);
    cue.set_can_target(false);
    let pill = widgets::label("\u{2193} more", &["k-scroll-pill"]);
    pill.set_hexpand(true);
    pill.set_halign(gtk::Align::Center);
    cue.append(&pill);
    cue.set_visible(false);
    overlay.add_overlay(&cue);

    let update = |adj: &gtk::Adjustment, cue_weak: &glib::WeakRef<gtk::Box>| {
        if let Some(cue) = cue_weak.upgrade() {
            let max = adj.upper() - adj.page_size();
            let more = max > 4.0 && adj.value() < max - 2.0;
            cue.set_visible(more);
        }
    };
    let adj = scroll.vadjustment();
    let c1 = cue.downgrade();
    adj.connect_value_changed(move |a| update(a, &c1));
    let c2 = cue.downgrade();
    adj.connect_changed(move |a| update(a, &c2));
    let c3 = cue.downgrade();
    adj.connect_notify_local(Some("page-size"), move |a, _| update(a, &c3));

    (overlay, scroll)
}

/// Wrapping footer key-cap strip using `.footer .key` badges so hints fit
/// narrow drawers without clipping into a single sentence.
pub fn footer_hints(hints: &[(&str, &str)]) -> WrapBox {
    let wb = WrapBox::new(8, 4);
    wb.add_css_class("k-footer-hints");
    for (k, what) in hints {
        let pair = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let key = widgets::label(k, &["key"]);
        key.set_valign(gtk::Align::Center);
        let txt = widgets::label(what, &["k-hint-text"]);
        txt.set_valign(gtk::Align::Center);
        pair.append(&key);
        pair.append(&txt);
        wb.append(&pair);
    }
    wb
}

/// One directed spline connecting two GTK widgets inside [`flow_canvas`].
pub struct FlowEdge {
    /// Source widget (edge starts on its right edge).
    pub from: gtk::Widget,
    /// Destination widget (edge ends at the midpoint of its left edge).
    pub to: gtk::Widget,
    /// Vertical anchor fraction (`0.0..=1.0`) along the right edge of `from`.
    pub from_y_frac: f64,
    /// Semantic edge tone (`None` uses neutral `ink.fg`).
    pub tone: Option<Status>,
    /// Draws a dashed standby line using `ink.idle` at 0.85 alpha.
    pub dashed: bool,
    /// Draws an arrowhead at `to`.
    pub arrow: bool,
}

/// Column wrapper for [`flow_canvas`] whose header aligns with its nodes.
/// Returns `(outer_column, node_container)`.
pub fn flow_column(title: &str) -> (gtk::Box, gtk::Box) {
    let wrap = gtk::Box::new(gtk::Orientation::Vertical, 4);
    wrap.set_hexpand(true);
    let h = label(title, &["k-map-col-hdr"]);
    h.set_xalign(0.0);
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 6);
    inner.set_vexpand(true);
    inner.set_valign(gtk::Align::Center);
    wrap.append(&h);
    wrap.append(&inner);
    (wrap, inner)
}

/// Real-Pango node box for [`flow_canvas`]. Dashed nodes use the idle border.
pub fn flow_node(title: &str, subtitle: &str, tone: Option<Status>, dashed: bool) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 1);
    b.add_css_class("k-map-node");
    let border_tone = if dashed { Some(Status::Idle) } else { tone };
    b.add_css_class(tone_class(border_tone));
    let t = ellipsized(
        title,
        &["k-map-title", tone_class(tone)],
        gtk::pango::EllipsizeMode::End,
    );
    let s = ellipsized(subtitle, &["k-map-sub"], gtk::pango::EllipsizeMode::End);
    b.append(&t);
    b.append(&s);
    b
}

/// Hybrid flow diagram: real GTK Pango node columns over a background
/// `DrawingArea` that connects widget bounds with Bezier splines colored from
/// [`Ink`]. Dashed edges always stroke with `ink.idle` at 0.85 alpha for 3:1
/// contrast.
pub fn flow_canvas(columns: &impl IsA<gtk::Widget>, edges: Vec<FlowEdge>) -> gtk::Overlay {
    let overlay = gtk::Overlay::new();
    overlay.add_css_class("k-flow-overlay");
    let columns = columns.as_ref();
    columns.set_hexpand(true);

    let weak_edges: Vec<_> = edges
        .into_iter()
        .map(|e| {
            (
                e.from.downgrade(),
                e.to.downgrade(),
                e.from_y_frac,
                e.tone,
                e.dashed,
                e.arrow,
            )
        })
        .collect();

    let bg = gtk::DrawingArea::new();
    bg.set_hexpand(true);
    bg.set_vexpand(true);
    bg.set_can_target(false);
    bg.set_draw_func(move |area, cr, _w, _h| {
        let ink = Ink::of(area);
        for (from_w, to_w, from_y_frac, tone, dashed, arrow) in &weak_edges {
            let (Some(from), Some(to)) = (from_w.upgrade(), to_w.upgrade()) else {
                continue;
            };
            let (Some(a), Some(b)) = (from.compute_bounds(area), to.compute_bounds(area)) else {
                continue;
            };
            let x0 = (a.x() + a.width()) as f64;
            let y0 = (a.y() + a.height() * *from_y_frac as f32) as f64;
            let x1 = b.x() as f64;
            let y1 = (b.y() + b.height() * 0.5) as f64;
            if x1 <= x0 + 2.0 {
                continue;
            }
            let col = if *dashed {
                ink.idle
            } else {
                tone_ink(*tone, &ink)
            };
            let alpha = if *dashed { 0.85 } else { 0.90 };
            cr.set_source_rgba(col.0, col.1, col.2, alpha);
            cr.set_line_width(if *dashed { 1.3 } else { 1.8 });
            if *dashed {
                cr.set_dash(&[3.5, 3.0], 0.0);
            } else {
                cr.set_dash(&[], 0.0);
            }
            let end_x = if *arrow { x1 - 4.5 } else { x1 };
            let dx = (end_x - x0) * 0.55;
            cr.move_to(x0, y0);
            cr.curve_to(x0 + dx, y0, end_x - dx, y1, end_x, y1);
            let _ = cr.stroke();

            if *arrow {
                cr.set_dash(&[], 0.0);
                cr.move_to(x1, y1);
                cr.line_to(x1 - 5.5, y1 - 3.0);
                cr.line_to(x1 - 5.5, y1 + 3.0);
                cr.close_path();
                let _ = cr.fill();
            }
        }
    });
    overlay.set_child(Some(&bg));
    overlay.add_overlay(columns);
    overlay.set_measure_overlay(columns, true);
    // Queue a redraw after initial layout so compute_bounds has real coordinates.
    let bg_weak = bg.downgrade();
    columns.add_tick_callback(move |_, _| {
        if let Some(area) = bg_weak.upgrade() {
            area.queue_draw();
        }
        gtk::glib::ControlFlow::Break
    });
    overlay
}

/// Wrapping legend bar with solid or dashed colored line swatches.
pub fn legend_bar(items: &[(&str, Option<Status>, bool)]) -> WrapBox {
    let wb = WrapBox::new(10, 3);
    wb.add_css_class("k-legend");
    for (text, tone, dashed) in items {
        let item = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        let swatch = gtk::DrawingArea::new();
        swatch.set_content_width(14);
        swatch.set_content_height(10);
        swatch.set_valign(gtk::Align::Center);
        let t = *tone;
        let d = *dashed;
        swatch.set_draw_func(move |area, cr, w, h| {
            let ink = Ink::of(area);
            let col = if d { ink.idle } else { tone_ink(t, &ink) };
            cr.set_source_rgba(col.0, col.1, col.2, 0.95);
            cr.set_line_width(2.0);
            if d {
                cr.set_dash(&[3.0, 2.5], 0.0);
            }
            cr.move_to(0.0, h as f64 * 0.5);
            cr.line_to(w as f64, h as f64 * 0.5);
            let _ = cr.stroke();
        });
        let l = widgets::label(text, &["k-legend-label"]);
        l.set_valign(gtk::Align::Center);
        item.append(&swatch);
        item.append(&l);
        wb.append(&item);
    }
    wb
}

/// Key-chord chip where `font-size` lives strictly on the inner label so
/// GTK padding scales cleanly in `em` without compounding.
pub fn chord_chip(chord: &str, tone: Option<Status>) -> gtk::Box {
    let chip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    chip.add_css_class("k-chord-cap");
    if let Some(t) = tone {
        chip.add_css_class(tone_class(Some(t)));
    }
    chip.set_valign(gtk::Align::Center);
    let txt = widgets::label(chord, &["k-chord-text", "num"]);
    txt.set_valign(gtk::Align::Center);
    txt.set_ellipsize(gtk::pango::EllipsizeMode::None);
    chip.append(&txt);
    chip
}

/// Press-again confirmation button for destructive actions. First click arms
/// for 3 seconds (`confirm_label`, `.k-burn`); second click executes and
/// disables the button while the caller acts on it.
pub fn confirm_button(
    idle_label: &str,
    confirm_label: &str,
    on_confirm: impl Fn() + 'static,
) -> gtk::Button {
    let btn = gtk::Button::with_label(idle_label);
    btn.add_css_class("flat-chip");
    btn.add_css_class("k-mini");
    btn.set_focus_on_click(false);
    let armed = Rc::new(Cell::new(false));
    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    let idle = idle_label.to_owned();
    let confirm = confirm_label.to_owned();

    let timer_destroy = timer.clone();
    btn.connect_destroy(move |_| {
        if let Some(id) = timer_destroy.borrow_mut().take() {
            id.remove();
        }
    });

    let armed_c = armed.clone();
    let timer_c = timer.clone();
    let btn_weak = btn.downgrade();
    btn.connect_clicked(move |b| {
        if armed_c.get() {
            if let Some(id) = timer_c.borrow_mut().take() {
                id.remove();
            }
            armed_c.set(false);
            b.remove_css_class("k-burn");
            b.set_label(&idle);
            b.set_sensitive(false);
            on_confirm();
            return;
        }
        armed_c.set(true);
        b.add_css_class("k-burn");
        b.set_label(&confirm);
        let a2 = armed_c.clone();
        let t2 = timer_c.clone();
        let bw = btn_weak.clone();
        let idle2 = idle.clone();
        let src = glib::timeout_add_local_once(Duration::from_secs(3), move || {
            t2.borrow_mut().take();
            a2.set(false);
            if let Some(btn) = bw.upgrade() {
                btn.remove_css_class("k-burn");
                btn.set_label(&idle2);
            }
        });
        if let Some(old) = timer_c.borrow_mut().replace(src) {
            old.remove();
        }
    });
    btn
}

/// Compact segmented control inside a recessed `@ba_well` track.
pub fn segmented<T: Copy + Eq + 'static>(
    items: &[(T, &str)],
    active: T,
    on_change: impl Fn(T) + 'static,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    row.add_css_class("k-seg");
    row.set_valign(gtk::Align::Center);
    let buttons: Rc<RefCell<Vec<(T, gtk::Button)>>> = Rc::new(RefCell::new(Vec::new()));
    let cb = Rc::new(on_change);
    for &(id, text) in items {
        let btn = gtk::Button::with_label(text);
        btn.set_focus_on_click(false);
        if id == active {
            btn.add_css_class("active");
        }
        let buttons_c = buttons.clone();
        let cb_c = cb.clone();
        btn.connect_clicked(move |_| {
            for (bid, b) in buttons_c.borrow().iter() {
                if *bid == id {
                    b.add_css_class("active");
                } else {
                    b.remove_css_class("active");
                }
            }
            cb_c(id);
        });
        row.append(&btn);
        buttons.borrow_mut().push((id, btn));
    }
    row
}

/// Wrapping strip of filter pills with optional tabular count badges.
pub fn filter_chips<T: Copy + Eq + 'static>(
    items: &[(T, &str, Option<u32>)],
    active: T,
    on_pick: impl Fn(T) + 'static,
) -> WrapBox {
    let wb = WrapBox::new(5, 4);
    wb.add_css_class("k-chips");
    let buttons: Rc<RefCell<Vec<(T, gtk::Button)>>> = Rc::new(RefCell::new(Vec::new()));
    let cb = Rc::new(on_pick);
    for &(id, name, count) in items {
        let label_text = match count {
            Some(n) => format!("{name} {n}"),
            None => name.to_owned(),
        };
        let btn = gtk::Button::with_label(&label_text);
        btn.add_css_class("k-chip");
        btn.set_focus_on_click(false);
        if id == active {
            btn.add_css_class("active");
        }
        let buttons_c = buttons.clone();
        let cb_c = cb.clone();
        btn.connect_clicked(move |_| {
            for (bid, b) in buttons_c.borrow().iter() {
                if *bid == id {
                    b.add_css_class("active");
                } else {
                    b.remove_css_class("active");
                }
            }
            cb_c(id);
        });
        wb.append(&btn);
        buttons.borrow_mut().push((id, btn));
    }
    wb
}

/// Collapsible card section with an animated disclosure chevron.
pub fn fold(
    title: &str,
    detail: Option<&str>,
    open: bool,
    body: &impl IsA<gtk::Widget>,
) -> gtk::Box {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.add_css_class("k-fold");
    if open {
        outer.add_css_class("open");
    }

    let head = gtk::Button::new();
    head.add_css_class("k-fold-head");
    head.set_focus_on_click(false);
    let hrow = gtk::Box::new(gtk::Orientation::Horizontal, 7);
    let chev = widgets::label("\u{25b8}", &["chevron"]);
    chev.set_valign(gtk::Align::Center);
    let title_lbl = ellipsized(title, &["bright"], gtk::pango::EllipsizeMode::End);
    title_lbl.set_hexpand(true);
    title_lbl.set_valign(gtk::Align::Center);
    hrow.append(&chev);
    hrow.append(&title_lbl);
    if let Some(d) = detail.filter(|s| !s.is_empty()) {
        let dl = ellipsized(d, &["k-meta", "num"], gtk::pango::EllipsizeMode::End);
        dl.set_valign(gtk::Align::Center);
        hrow.append(&dl);
    }
    head.set_child(Some(&hrow));

    let body_wrap = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body_wrap.add_css_class("k-fold-body");
    body_wrap.append(body.as_ref());
    body_wrap.set_visible(open);

    let outer_w = outer.downgrade();
    let body_w = body_wrap.downgrade();
    head.connect_clicked(move |_| {
        if let (Some(o), Some(bw)) = (outer_w.upgrade(), body_w.upgrade()) {
            let next = !bw.is_visible();
            bw.set_visible(next);
            if next {
                o.add_css_class("open");
            } else {
                o.remove_css_class("open");
            }
        }
    });

    outer.append(&head);
    outer.append(&body_wrap);
    outer
}

/// Shared horizontal slider/scrubber styled by `scale.k-slider`.
pub fn slider(min: f64, max: f64, value: f64) -> gtk::Scale {
    let hi = if max > min { max } else { min + 1.0 };
    let sc = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, hi, (hi - min) / 100.0);
    sc.add_css_class("k-slider");
    sc.set_draw_value(false);
    sc.set_hexpand(true);
    sc.set_value(value.clamp(min, hi));
    sc
}

/// Aligned multi-column table grid with subtle header row.
pub fn table_grid(headers: &[&str], rows: Vec<Vec<gtk::Widget>>) -> gtk::Grid {
    let grid = gtk::Grid::new();
    grid.add_css_class("k-table");
    grid.set_column_spacing(8);
    grid.set_row_spacing(5);
    for (c, h) in headers.iter().enumerate() {
        let lbl = label(h, &["k-table-hdr"]);
        lbl.set_xalign(0.0);
        grid.attach(&lbl, c as i32, 0, 1, 1);
    }
    for (r, row) in rows.into_iter().enumerate() {
        for (c, cell) in row.into_iter().enumerate() {
            cell.set_valign(gtk::Align::Center);
            grid.attach(&cell, c as i32, (r + 1) as i32, 1, 1);
        }
    }
    grid
}

/// Minimum resolved Pango font size at default drawer scale (in pixels).
pub const DEFAULT_FONT_FLOOR_PX: f64 = 10.4;

/// Recursively verifies that every visible non-empty `gtk::Label` under `root`
/// resolves to at least `min_px`.
pub fn assert_font_floor(root: &impl IsA<gtk::Widget>, min_px: f64, context: &str) {
    fn walk(w: &gtk::Widget, min_px: f64, context: &str) {
        if !w.is_visible() {
            return;
        }
        if let Some(l) = w.downcast_ref::<gtk::Label>()
            && !l.text().is_empty()
            && let Some(fd) = l.pango_context().font_description()
        {
            let raw = fd.size() as f64 / gtk::pango::SCALE as f64;
            let px = if fd.is_size_absolute() {
                raw
            } else {
                raw * 96.0 / 72.0
            };
            assert!(
                px >= min_px,
                "{context}: label {:?} resolved to {px:.2}px (< {min_px:.2}px floor)",
                l.text()
            );
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            walk(&ch, min_px, context);
            c = ch.next_sibling();
        }
    }
    walk(root.as_ref(), min_px, context);
}

/// Verifies that `panel`'s minimum horizontal size does not exceed `max_width`.
pub fn assert_width_fit(panel: &impl IsA<gtk::Widget>, max_width: i32, context: &str) {
    let (min_w, _, _, _) = panel.as_ref().measure(gtk::Orientation::Horizontal, -1);
    assert!(
        min_w <= max_width,
        "{context}: panel min width {min_w}px exceeded {max_width}px"
    );
}

/// Returns the first CSS hex color literal (`#rgb`, `#rgba`, `#rrggbb`,
/// `#rrggbbaa`) in `src`, if any.
pub fn has_hex_color(src: &str) -> Option<String> {
    let bytes = src.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'#' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
                j += 1;
            }
            let len = j - (i + 1);
            let boundary = j == bytes.len()
                || (!bytes[j].is_ascii_alphanumeric() && bytes[j] != b'-' && bytes[j] != b'_');
            if matches!(len, 3 | 4 | 6 | 8) && boundary {
                return Some(src[i..j].to_string());
            }
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::config::{Config, Scale};
    use gtk::gdk;
    use std::time::Duration;

    fn pump(ms: u64) {
        let done = Rc::new(Cell::new(false));
        let d = done.clone();
        glib::timeout_add_local_once(Duration::from_millis(ms), move || d.set(true));
        let ctx = glib::MainContext::default();
        while !done.get() {
            ctx.iteration(true);
        }
    }

    #[test]
    fn base_css_and_kit_have_no_hardcoded_hex_colors() {
        assert_eq!(
            has_hex_color(crate::look::BASE_CSS),
            None,
            "look.css must use only @ba_* tokens"
        );
        assert_eq!(
            has_hex_color(include_str!("kit.rs")),
            None,
            "kit.rs must use only Ink tokens"
        );
    }

    #[test]
    fn detects_hex_colors_accurately() {
        let p = '#';
        assert_eq!(has_hex_color("color: @ba_fg;"), None);
        assert_eq!(has_hex_color(&format!("/* {p}123456789 */")), None);
        assert_eq!(has_hex_color(&format!("{p}add-btn {{}}")), None);
        assert_eq!(has_hex_color(&format!("{p}cafe_row {{}}")), None);
        assert_eq!(has_hex_color(&format!("{p}bad-1 {{}}")), None);
        assert_eq!(
            has_hex_color(&format!("color: {p}abc;")),
            Some(format!("{p}abc"))
        );
        assert_eq!(
            has_hex_color(&format!("color: {p}112233;")),
            Some(format!("{p}112233"))
        );
        assert_eq!(
            has_hex_color(&format!("color: {p}112233cc;")),
            Some(format!("{p}112233cc"))
        );
    }

    pub(crate) fn test_kit_on_display() {
        let Some(display) = gdk::Display::default() else {
            return;
        };
        let long_err = "org.freedesktop.PolicyKit1.Error.Failed: ".repeat(5) + "permission denied";

        for (label_name, scale, cap) in [
            ("default", Scale::Default, 400),
            ("large", Scale::Large, 500),
        ] {
            let cfg = Config {
                scale,
                ..Config::default()
            };
            let provider = gtk::CssProvider::new();
            provider.load_from_string(&crate::look::base_css_for(&cfg));
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );

            let win = gtk::Window::new();
            win.add_css_class("drawer");
            crate::look::sync_scale_classes(&win, scale);

            let panel = gtk::Box::new(gtk::Orientation::Vertical, 10);
            panel.add_css_class("panel");

            let tabs = widgets::Tabs::new(
                &[
                    (0, "Now"),
                    (1, "Wi-Fi"),
                    (2, "Map"),
                    (3, "Checks"),
                    (4, "Doctor"),
                    (5, "History"),
                ],
                true,
            );
            tabs.set_compact(true);
            panel.append(tabs.widget());

            let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
            content.append(&widgets::label("SECTION", &["section"]));
            let c = card(Some(Status::Burn), Emphasis::Tint);
            let b = badge("PORTAL", Some(Status::Burn));
            c.append(&heading(
                "CAPTIVE PORTAL",
                Some(b.upcast_ref()),
                Some(Status::Burn),
            ));
            c.append(&badge_row([
                badge("5 GHz", Some(Status::Frost)).upcast(),
                badge("WPA3", None).upcast(),
                badge("Saved", Some(Status::Go)).upcast(),
            ]));
            c.append(&section_kicker("DIAGNOSTICS"));
            c.append(&mark_row_detail(
                Mark::Fail,
                "gateway.example.internal:53",
                &long_err,
                Some(Status::Stop),
                Some(&long_err),
            ));
            c.append(&kv(&[
                ("Route", "wlan0", Some(Status::Go)),
                ("DNS", "192.0.2.53", None),
            ]));
            content.append(&c);

            let toggled = Rc::new(Cell::new(None));
            let t_cap = toggled.clone();
            let (sw_row, sw_handle) = switch_row(
                "kit:radio",
                "wlan0",
                Some("(iwd)"),
                true,
                true,
                move |want| {
                    t_cap.set(Some(want));
                },
            );
            sw_handle.switch().set_state(true);
            assert!(sw_handle.state());
            sw_handle.switch().set_active(false);
            assert_eq!(toggled.get(), Some(false));
            assert!(sw_handle.state(), "switch must wait for sync()");
            assert!(
                sw_handle.switch().is_active(),
                "visual knob must revert until sync()"
            );
            sw_handle.sync(false, true);
            assert!(!sw_handle.state());
            assert!(!sw_handle.switch().is_active());
            content.append(&sw_row);

            let act = gtk::Button::with_label("Select");
            let sg = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
            content.append(&list_row(
                None,
                "A-Very-Long-Access-Point-Name-For-Width-Testing",
                "-62 dBm",
                vec![
                    badge("WPA2", None).upcast(),
                    badge("PORTAL", Some(Status::Burn)).upcast(),
                ],
                Some(act.upcast_ref()),
                None,
                Some(Status::Burn),
                Some(&sg),
            ));

            let cols = gtk::Box::new(gtk::Orientation::Horizontal, 16);
            let (lw, lc) = flow_column("HOST");
            let (mw, mc) = flow_column("LINKS");
            let n1 = flow_node("host", "resolved", Some(Status::Frost), false);
            let n2 = flow_node("eth0", "carrier", Some(Status::Go), false);
            let n3 = flow_node("tun0", "standby", Some(Status::Idle), true);
            lc.append(&n1);
            mc.append(&n2);
            mc.append(&n3);
            cols.append(&lw);
            cols.append(&mw);
            let edges = vec![
                FlowEdge {
                    from: n1.clone().upcast(),
                    to: n2.upcast(),
                    from_y_frac: 0.5,
                    tone: Some(Status::Go),
                    dashed: false,
                    arrow: true,
                },
                FlowEdge {
                    from: n1.upcast(),
                    to: n3.upcast(),
                    from_y_frac: 0.5,
                    tone: Some(Status::Idle),
                    dashed: true,
                    arrow: false,
                },
            ];
            content.append(&flow_canvas(&cols, edges));
            content.append(&legend_bar(&[
                ("Link ok", Some(Status::Go), false),
                ("Standby", Some(Status::Idle), true),
                ("Egress", None, false),
            ]));
            content.append(&table_grid(
                &["IFACE", "VIA"],
                vec![vec![
                    label("eth0", &["k-table-cell", "bright"]).upcast(),
                    label("192.0.2.1", &["k-table-cell", "dim"]).upcast(),
                ]],
            ));

            content.append(&badge_row([
                chord_chip("Super+D", Some(Status::Frost)).upcast(),
                confirm_button("Revoke", "Confirm?", || {}).upcast(),
            ]));
            content.append(&segmented(&[(0, "1m"), (1, "1h"), (2, "1d")], 1, |_| {}));
            content.append(&filter_chips(
                &[(0, "All", Some(12)), (1, "Alerts", Some(2))],
                0,
                |_| {},
            ));
            content.append(&slider(0.0, 100.0, 62.0));
            content.append(&fold(
                "Details",
                Some("2 rows"),
                false,
                &label("Hidden body", &["k-meta"]),
            ));

            let (scroll_overlay, _scroll) = scroll_body(&content);
            panel.append(&scroll_overlay);

            let footer = gtk::Box::new(gtk::Orientation::Vertical, 0);
            footer.add_css_class("footer");
            footer.append(&footer_hints(&[
                ("1-6", "tabs"),
                ("arrows", "move"),
                ("Enter", "act"),
                ("Esc", "close"),
            ]));
            panel.append(&footer);

            win.set_child(Some(&panel));
            win.set_default_size(cap, 600);
            win.present();
            pump(40);

            assert_width_fit(&panel, cap, &format!("kit/{label_name}"));
            assert_font_floor(
                &panel,
                DEFAULT_FONT_FLOOR_PX * scale.factor(),
                &format!("kit/{label_name}"),
            );

            // Verify WrapBox::clear empties children cleanly.
            let wb = badge_row([badge("A", Some(Status::Go)).upcast()]);
            assert!(wb.first_child().is_some());
            wb.clear();
            assert!(wb.first_child().is_none());

            win.destroy();
            gtk::style_context_remove_provider_for_display(&display, &provider);
        }
    }
}
