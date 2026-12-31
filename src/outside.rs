//! A click outside the panel closes the drawer and lands where it was aimed.
//!
//! A drawer's window covers its monitor so the panel can animate anywhere on
//! it, and holds the keyboard while open, so keys work without a click. Left
//! at that it is a modal: it eats the click that closes it and keeps the
//! keyboard from every other window. [`Outside`] narrows it to the panel:
//!
//! - the window takes pointer input on the panel only, so a click anywhere
//!   else goes to whatever is there;
//! - [`press`](crate::press) reports that click and the drawer closes;
//! - closing gives up the keyboard and the pointer at once, before the close
//!   animation, so the clicked window has both right away.
//!
//! Where the compositor can't report presses (sway, niri), or stops, the
//! window keeps the monitor and the drawer's own outside-click handler closes
//! it: that click is spent, but the keyboard is on demand, so a click on
//! another monitor takes it.
//!
//! With a touch screen attached the window keeps the monitor too, since
//! Hyprland reports no taps. A click outside on that monitor closes the
//! drawer and is spent; one on another monitor still lands.

use crate::press::{Busy, Event, Press, Presses, settle, watch_events};
use crate::{Rect, drawers, hypr, ipc};
use gtk::prelude::*;
use gtk::{cairo, glib};
use gtk4_layer_shell::{KeyboardMode, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// How soon after an outside press on the bar a toggle is that same press.
const SAME_CLICK: Duration = Duration::from_millis(600);

enum Msg {
    /// Presses are being reported (or can't be) for this opening.
    Watching(Option<Presses>),
    /// A press, and the layer surfaces at that moment (`None` when Hyprland
    /// did not say).
    Press(Press, Option<Vec<(String, hypr::Layer)>>),
    /// Presses are no longer reported.
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegionKey {
    Closed,
    Panel(i32, i32, i32, i32),
    Monitor,
}

pub(crate) fn rect_int(r: Rect) -> (i32, i32, i32, i32) {
    (
        r.x.floor() as i32,
        r.y.floor() as i32,
        r.w.ceil() as i32 + 1,
        r.h.ceil() as i32 + 1,
    )
}

pub struct Outside {
    window: gtk::Window,
    name: String,
    on_outside: RefCell<Option<Box<dyn Fn()>>>,
    rect: Cell<Rect>,
    last_region: Cell<Option<RegionKey>>,
    open: Cell<bool>,
    /// Counts openings, so a late message from an earlier one is ignored.
    opening: Cell<u64>,
    presses: RefCell<Option<Presses>>,
    /// This opening's messages. Closing it makes the threads that send them
    /// drop what they hold, binds included.
    feed: RefCell<Option<async_channel::Receiver<Msg>>>,
    bar: RefCell<String>,
    bar_press: Cell<Option<Instant>>,
}

impl Outside {
    /// For `window`, whose layer-shell namespace is `name`. Then call
    /// [`connect`](Self::connect).
    pub fn new(window: &impl IsA<gtk::Window>, name: &str) -> Rc<Outside> {
        let o = Rc::new(Outside {
            window: window.clone().upcast(),
            name: name.to_owned(),
            on_outside: RefCell::new(None),
            rect: Cell::default(),
            last_region: Cell::new(None),
            open: Cell::new(false),
            opening: Cell::new(0),
            presses: RefCell::new(None),
            feed: RefCell::new(None),
            bar: RefCell::new("waybar".to_owned()),
            bar_press: Cell::new(None),
        });
        let w = Rc::downgrade(&o);
        o.window.connect_map(move |_| {
            if let Some(o) = w.upgrade() {
                o.last_region.set(None);
                o.apply_region();
            }
        });
        o
    }

    /// What a press outside the panel does: close the drawer.
    pub fn connect(&self, f: impl Fn() + 'static) {
        *self.on_outside.borrow_mut() = Some(Box::new(f));
    }

    /// The bar's layer-shell namespace, when it is not `waybar`. A press on
    /// the bar closes the drawer and may be the first half of a toggle; see
    /// [`swallow_toggle`](Self::swallow_toggle).
    pub fn set_bar(&self, namespace: &str) {
        *self.bar.borrow_mut() = namespace.to_owned();
    }

    /// The panel moved or changed size, in window coordinates. Call it each
    /// time the panel is placed.
    pub fn placed(&self, rect: Rect) {
        self.rect.set(rect);
        self.apply_region();
    }

    /// Call it first in `show()`, every time, before the window is mapped.
    pub fn opened(self: &Rc<Self>) {
        if self.open.replace(true) {
            return;
        }
        self.bar_press.set(None);
        let opening = self.opening.get() + 1;
        self.opening.set(opening);
        self.window
            .set_keyboard_mode(if crate::expects_hyprland() || crate::expects_roadbed() {
                KeyboardMode::Exclusive
            } else {
                KeyboardMode::OnDemand
            });
        self.apply_region();

        let (tx, rx) = async_channel::unbounded::<Msg>();
        *self.feed.borrow_mut() = Some(rx.clone());
        let (name, busy) = (self.name.clone(), Busy::new());
        std::thread::spawn(move || {
            let is_roadbed = crate::active_candidate().is_some_and(|c| c.name == crate::ROADBED);
            let on_event = {
                let tx = tx.clone();
                move |e| {
                    let _ = tx.send_blocking(match e {
                        Event::Press(p) => {
                            let layers = if is_roadbed {
                                crate::roadbed::layers()
                                    .ok()
                                    .map(|ls| roadbed_layers_to_hypr(&ls))
                            } else {
                                hypr::layers().ok()
                            };
                            Msg::Press(p, layers)
                        }
                        Event::Lost => Msg::Lost,
                    });
                }
            };
            // Once the feed is closed this drops the binds instead.
            let _ = tx.send_blocking(Msg::Watching(watch_events(&name, on_event)));
            drop(busy);
        });
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(msg) = rx.recv().await {
                let Some(o) = Self::current(&me, opening) else {
                    break;
                };
                o.handle(msg);
            }
            // The reader holds a sender, so a `Presses` left in the queue
            // would keep itself alive.
            rx.close();
            while rx.try_recv().is_ok() {}
        });
    }

    /// Call it first in `hide()`: from here the drawer is only a picture.
    pub fn closing(&self) {
        if !self.open.replace(false) {
            return;
        }
        self.stop();
        self.window.set_keyboard_mode(KeyboardMode::None);
        self.apply_region();
    }

    /// Call it before the process exits, whether the drawer is open, closing
    /// or closed: removes the binds and waits for that, which
    /// [`closing`](Self::closing) leaves to a thread. Waits at most 800 ms; a
    /// compositor that hangs for longer may keep the binds until a drawer of
    /// this name opens again.
    pub fn shutdown(&self) {
        self.open.set(false);
        self.stop();
        settle(ipc::TIMEOUT);
    }

    /// Ends this opening's reports and starts removing its binds.
    fn stop(&self) {
        if let Some(rx) = self.feed.borrow_mut().take() {
            rx.close();
            while rx.try_recv().is_ok() {}
        }
        self.presses.borrow_mut().take();
    }

    /// Presses aren't reported (any more): the window has to see outside
    /// clicks itself, and must let a click elsewhere take the keyboard.
    fn fall_back(&self) {
        self.presses.borrow_mut().take();
        self.window.set_keyboard_mode(KeyboardMode::OnDemand);
        self.apply_region();
    }

    /// Whether a toggle is the second half of a click on the bar that has
    /// already closed the drawer. Call it before opening on a toggle, and
    /// stay closed when it says so: the press closed the drawer, and the bar
    /// then runs its command for the same press. A press that opened another
    /// drawer was not for this one.
    pub fn swallow_toggle(&self) -> bool {
        self.bar_press
            .take()
            .is_some_and(|t| t.elapsed() < SAME_CLICK && !drawers::told_since(t))
    }

    /// The opening a message belongs to, unless it has been closed since.
    fn current(me: &Weak<Self>, opening: u64) -> Option<Rc<Self>> {
        let o = me.upgrade()?;
        (o.open.get() && o.opening.get() == opening).then_some(o)
    }

    fn handle(self: &Rc<Self>, msg: Msg) {
        match msg {
            Msg::Watching(p) => match p.filter(|p| !p.lost()) {
                Some(p) => {
                    *self.presses.borrow_mut() = Some(p);
                    self.apply_region();
                }
                None => self.fall_back(),
            },
            Msg::Lost => self.fall_back(),
            // Without the layers a press on the panel looks like one outside.
            Msg::Press(_, None) => {}
            Msg::Press(p, Some(layers)) => {
                let seen = Seen {
                    layers: &layers,
                    name: &self.name,
                    pid: std::process::id().into(),
                    panel: self.rect.get(),
                    keeps_monitor: self.window.surface().is_some_and(|s| has_touch(&s)),
                };
                match seen.verdict(
                    p,
                    |x, y| on_popup(self.window.upcast_ref(), x, y),
                    || {
                        let configured = self.bar.borrow();
                        crate::handoff::active_bar_namespace(&configured)
                    },
                ) {
                    Verdict::Inside => return,
                    Verdict::Outside { bar } => self.bar_press.set(bar.then(Instant::now)),
                }
                if let Some(f) = self.on_outside.borrow().as_ref() {
                    f();
                }
            }
        }
    }

    /// Takes the pointer on the panel while open, nowhere while closing, and
    /// everywhere when only the window itself can see an outside click.
    fn apply_region(&self) {
        let Some(surface) = self.window.surface() else {
            return;
        };
        let key = if !self.open.get() {
            RegionKey::Closed
        } else if self.presses.borrow().is_some() && !has_touch(&surface) {
            let r = self.rect.get();
            if r.w <= 0.0 || r.h <= 0.0 {
                return;
            }
            let (x, y, w, h) = rect_int(r);
            RegionKey::Panel(x, y, w, h)
        } else {
            RegionKey::Monitor
        };
        if self.last_region.get() == Some(key) {
            return;
        }
        match key {
            RegionKey::Closed => {
                surface.set_input_region(Some(&cairo::Region::create()));
            }
            RegionKey::Panel(x, y, w, h) => {
                surface.set_input_region(Some(&cairo::Region::create_rectangle(
                    &cairo::RectangleInt::new(x, y, w, h),
                )));
            }
            RegionKey::Monitor => {
                surface.set_input_region(None);
            }
        }
        self.last_region.set(Some(key));
        // The region travels with the next frame.
        surface.queue_render();
    }
}

/// Where a press was, as far as the drawer cares.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Verdict {
    /// On the panel or one of its menus.
    Inside,
    Outside {
        /// The bar got the press, so a toggle may follow.
        bar: bool,
    },
}

/// What was on screen at a press.
struct Seen<'a> {
    layers: &'a [(String, hypr::Layer)],
    /// The drawer's namespace and process.
    name: &'a str,
    pid: i64,
    /// In window coordinates.
    panel: Rect,
    /// The window takes every press on its monitor, not just the panel's.
    keeps_monitor: bool,
}

impl Seen<'_> {
    fn verdict(
        &self,
        p: Press,
        on_popup: impl Fn(f64, f64) -> bool,
        resolve_bar: impl FnOnce() -> String,
    ) -> Verdict {
        let own = self.own();
        if let Some(l) = own {
            let (x, y) = (p.x - l.x, p.y - l.y);
            if self.panel.contains(x, y) || on_popup(x, y) {
                return Verdict::Inside;
            }
        }
        let spent = self.keeps_monitor && own.is_some_and(|l| l.contains(p.x, p.y));
        Verdict::Outside {
            bar: !spent && self.on_bar(p, resolve_bar),
        }
    }

    /// The drawer's surface. A development build has the same namespace, so
    /// the process decides; not when a sandbox gives it another id.
    fn own(&self) -> Option<&hypr::Layer> {
        let mine = || {
            self.layers
                .iter()
                .map(|(_, l)| l)
                .filter(|l| l.namespace == self.name)
        };
        mine()
            .find(|l| l.pid == Some(self.pid))
            .or_else(|| mine().next())
    }

    fn on_bar(&self, p: Press, resolve_bar: impl FnOnce() -> String) -> bool {
        let bar = resolve_bar();
        let mut bars = self
            .layers
            .iter()
            .filter(|(_, l)| crate::handoff::matches_bar_namespace(&l.namespace, &bar))
            .peekable();
        if bars.peek().is_some() {
            return bars.any(|(_, l)| l.contains(p.x, p.y));
        }
        // No bar by that name: anything that isn't wallpaper, which is
        // levels 2 (top) and 3 (overlay).
        self.layers.iter().any(|(level, l)| {
            l.namespace != self.name && (level == "2" || level == "3") && l.contains(p.x, p.y)
        })
    }
}

fn roadbed_layers_to_hypr(
    surfaces: &[crate::roadbed::RoadbedLayerSurface],
) -> Vec<(String, hypr::Layer)> {
    surfaces
        .iter()
        .map(crate::roadbed::RoadbedLayerSurface::to_hypr_layer)
        .collect()
}

/// A touch screen is attached. Hyprland reports mouse presses only, so there
/// the window keeps the monitor: a tap outside closes the drawer, and is
/// spent.
fn has_touch(surface: &gtk::gdk::Surface) -> bool {
    surface
        .display()
        .default_seat()
        .is_some_and(|s| s.capabilities().contains(gtk::gdk::SeatCapabilities::TOUCH))
}

/// Whether a point is on an open popover or menu, which may reach past the
/// panel and is a surface of its own.
fn on_popup(w: &gtk::Widget, x: f64, y: f64) -> bool {
    let mut child = w.first_child();
    while let Some(c) = child {
        if let Some(p) = c.downcast_ref::<gtk::Popover>()
            && p.is_mapped()
            && let Some(s) = p.surface().and_downcast::<gtk::gdk::Popup>()
        {
            let (px, py) = (s.position_x() as f64, s.position_y() as f64);
            if x >= px && y >= py && x < px + s.width() as f64 && y < py + s.height() as f64 {
                return true;
            }
        }
        if on_popup(&c, x, y) {
            return true;
        }
        child = c.next_sibling();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(level: &str, ns: &str, pid: i64, r: [f64; 4]) -> (String, hypr::Layer) {
        let l = hypr::Layer {
            x: r[0],
            y: r[1],
            w: r[2],
            h: r[3],
            namespace: ns.into(),
            pid: Some(pid),
        };
        (level.into(), l)
    }

    /// The drawer (process 7) on the second of two monitors, its panel at
    /// 100,100 in the window, and a bar under each.
    fn screen() -> Vec<(String, hypr::Layer)> {
        vec![
            layer("0", "wallpaper", 1, [0.0, 0.0, 2000.0, 1000.0]),
            layer("1", "waybar", 2, [0.0, 960.0, 1000.0, 40.0]),
            layer("1", "waybar", 2, [1000.0, 960.0, 1000.0, 40.0]),
            layer("3", "drawer", 7, [1000.0, 0.0, 1000.0, 960.0]),
            layer("3", "notifications", 3, [1600.0, 20.0, 300.0, 80.0]),
        ]
    }

    fn at(layers: &[(String, hypr::Layer)], keeps_monitor: bool, x: f64, y: f64) -> Verdict {
        let seen = Seen {
            layers,
            name: "drawer",
            pid: 7,
            panel: Rect {
                x: 100.0,
                y: 100.0,
                w: 200.0,
                h: 300.0,
            },
            keeps_monitor,
        };
        // A menu that reaches past the panel.
        seen.verdict(
            Press { x, y },
            |x, y| x > 300.0 && x < 350.0 && y > 100.0 && y < 150.0,
            || "waybar".to_owned(),
        )
    }

    const OUT: Verdict = Verdict::Outside { bar: false };
    const BAR: Verdict = Verdict::Outside { bar: true };

    #[test]
    fn tells_the_panel_from_the_rest() {
        let s = screen();
        assert_eq!(at(&s, false, 1200.0, 200.0), Verdict::Inside);
        assert_eq!(at(&s, false, 1320.0, 120.0), Verdict::Inside);
        assert_eq!(at(&s, false, 1500.0, 500.0), OUT);
        // The same spot on the other monitor.
        assert_eq!(at(&s, false, 200.0, 200.0), OUT);
    }

    #[test]
    fn only_the_bar_starts_a_toggle() {
        let s = screen();
        assert_eq!(at(&s, false, 1500.0, 980.0), BAR);
        assert_eq!(at(&s, false, 500.0, 980.0), BAR);
        assert_eq!(at(&s, false, 1700.0, 50.0), OUT, "a notification");
    }

    #[test]
    fn gantry_surface_counts_as_the_bar() {
        let mut s = screen();
        for (_, l) in &mut s {
            if l.namespace == "waybar" {
                l.namespace = "gantry".into();
            }
        }
        assert_eq!(at(&s, false, 1500.0, 980.0), BAR);
        assert_eq!(at(&s, false, 1700.0, 50.0), OUT, "a notification");
    }

    #[test]
    fn without_a_bar_of_that_name_any_panel_may_be_one() {
        let mut s = screen();
        s.retain(|(_, l)| l.namespace != "waybar");
        assert_eq!(at(&s, false, 1700.0, 50.0), BAR);
        assert_eq!(at(&s, false, 500.0, 500.0), OUT, "wallpaper");
    }

    #[test]
    fn a_press_the_window_takes_never_reaches_the_bar() {
        let mut s = screen();
        // A bar that reserves nothing, under the window.
        s[2].1.y = 900.0;
        assert_eq!(at(&s, true, 1500.0, 920.0), OUT);
        assert_eq!(at(&s, false, 1500.0, 920.0), BAR);
        assert_eq!(at(&s, true, 500.0, 980.0), BAR, "the other monitor's");
    }

    #[test]
    fn a_development_drawer_is_not_this_one() {
        let mut s = screen();
        s.insert(0, layer("3", "drawer", 8, [0.0, 0.0, 1000.0, 960.0]));
        assert_eq!(at(&s, false, 1200.0, 200.0), Verdict::Inside);
        assert_eq!(at(&s, false, 200.0, 200.0), OUT);
        // A sandboxed process has another id outside.
        s.remove(0);
        s[3].1.pid = Some(99);
        assert_eq!(at(&s, false, 1200.0, 200.0), Verdict::Inside);
    }

    #[test]
    fn roadbed_layers_drive_verdicts_across_dual_pbp_outputs() {
        use crate::roadbed::RoadbedLayerSurface;
        let rb = vec![
            RoadbedLayerSurface {
                namespace: "wallpaper".into(),
                output: "DP-3".into(),
                layer: "background".into(),
                x: 0.0,
                y: 0.0,
                width: 2560.0,
                height: 1440.0,
                pid: Some(1),
            },
            RoadbedLayerSurface {
                namespace: "gantry".into(),
                output: "DP-3".into(),
                layer: "bottom".into(),
                x: 0.0,
                y: 1400.0,
                width: 2560.0,
                height: 40.0,
                pid: Some(2),
            },
            RoadbedLayerSurface {
                namespace: "gantry".into(),
                output: "DP-2".into(),
                layer: "top".into(),
                x: 2560.0,
                y: 1400.0,
                width: 2560.0,
                height: 40.0,
                pid: Some(2),
            },
            RoadbedLayerSurface {
                namespace: "drawer".into(),
                output: "DP-2".into(),
                layer: "overlay".into(),
                x: 2560.0,
                y: 0.0,
                width: 2560.0,
                height: 1400.0,
                pid: Some(7),
            },
            RoadbedLayerSurface {
                namespace: "notifications".into(),
                output: "DP-3".into(),
                layer: "overlay".into(),
                x: 2100.0,
                y: 20.0,
                width: 300.0,
                height: 80.0,
                pid: Some(3),
            },
        ];
        let layers = roadbed_layers_to_hypr(&rb);
        assert_eq!(layers[0].0, "0");
        assert_eq!(layers[1].0, "1");
        assert_eq!(layers[2].0, "2");
        assert_eq!(layers[3].0, "3");
        assert_eq!(layers[4].0, "3");

        // Drawer panel at (100,100) inside DP-2 => global (2660..2860, 100..400).
        assert_eq!(at(&layers, false, 2760.0, 200.0), Verdict::Inside);
        assert_eq!(at(&layers, false, 3500.0, 500.0), OUT);
        assert_eq!(at(&layers, false, 3000.0, 1420.0), BAR);
        assert_eq!(at(&layers, false, 1200.0, 1420.0), BAR);
        assert_eq!(at(&layers, false, 1200.0, 500.0), OUT);
        assert_eq!(at(&layers, false, 2200.0, 50.0), OUT);

        let mut no_bar = layers.clone();
        no_bar.retain(|(_, l)| l.namespace != "gantry");
        assert_eq!(at(&no_bar, false, 2200.0, 50.0), BAR);
        assert_eq!(at(&no_bar, false, 1200.0, 500.0), OUT);
    }
}
