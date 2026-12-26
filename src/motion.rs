//! How a drawer opens and closes, the same in every app.
//!
//! [`Spring`] is a single-child container that draws its child offset, faded
//! and unfolding from an origin, driven by a damped spring on the frame
//! clock. The panel unfolds out of the bar icon ([`Motion::PANEL`]); rows and
//! tiles slide and fade in after it ([`Motion::ROW`], [`stagger`]).
//!
//! It never scales its child. GTK lays out and rasterizes text afresh at
//! every new scale, and Pango keeps each scaled font for the life of the
//! process: Switchyard's scaled open cost half a second of CPU, more with
//! every open, and its memory grew by about 15 MB each time. A test holds the
//! snapshot to it.

use gtk::glib;
use gtk::graphene::{Point, Rect};
use gtk::gsk::RoundedRect;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// How much of the child shows at progress 0, as a share of its size,
    /// unfolding from the origin. 1.0 shows all of it throughout.
    pub from_reveal: f64,
    /// Horizontal offset at progress 0, in pixels.
    pub from_dx: f64,
    /// Vertical offset at progress 0, in pixels.
    pub from_dy: f64,
    pub stiffness: f64,
    pub damping: f64,
}

impl Motion {
    /// The panel, out of the bar icon.
    pub const PANEL: Motion = Motion {
        from_reveal: 0.45,
        from_dx: 0.0,
        from_dy: 26.0,
        stiffness: 340.0,
        damping: 24.0,
    };
    /// A tile or row, after the panel.
    pub const ROW: Motion = Motion {
        from_reveal: 1.0,
        from_dx: 0.0,
        from_dy: 12.0,
        stiffness: 420.0,
        damping: 26.0,
    };
    /// A tile's nudge when the thing it stands for starts.
    pub const NUDGE: Motion = Motion {
        from_reveal: 1.0,
        from_dx: 0.0,
        from_dy: 4.0,
        stiffness: 600.0,
        damping: 18.0,
    };
}

impl Motion {
    /// The same motion arriving from the bar's side: up from a bottom bar,
    /// down from a top one, sideways from a side one.
    pub fn from_bar(self, edge: Option<crate::Edge>) -> Motion {
        let d = self.from_dx.abs().max(self.from_dy.abs());
        let (from_dx, from_dy) = match edge {
            Some(crate::Edge::Top) => (0.0, -d),
            Some(crate::Edge::Left) => (-d, 0.0),
            Some(crate::Edge::Right) => (d, 0.0),
            Some(crate::Edge::Bottom) | None => (0.0, d),
        };
        Motion {
            from_dx,
            from_dy,
            ..self
        }
    }
}

/// When the `n`th row of an opening drawer starts to move, in ms: after the
/// panel has mostly unfolded, a beat apart.
pub fn stagger(n: usize) -> u32 {
    70 + n.min(24) as u32 * 26
}

/// Room the panel's shadow takes outside it (`.panel` in the base CSS).
const SHADOW: f32 = 72.0;
/// The panel's corner radius in the base CSS.
const RADIUS: f32 = 16.0;

type OnDone = Box<dyn Fn()>;

mod imp {
    use super::*;

    pub struct Spring {
        pub progress: Cell<f64>,
        pub velocity: Cell<f64>,
        pub target: Cell<f64>,
        pub motion: Cell<Motion>,
        /// Origin of the reveal, in the child's coordinates.
        pub origin: Cell<(f64, f64)>,
        pub last_frame: Cell<i64>,
        /// Frame time (us) before which the animation holds still.
        pub start_at: Cell<i64>,
        pub delay_us: Cell<i64>,
        pub ticking: Cell<bool>,
        /// Closing uses a quick ease instead of the spring.
        pub closing: Cell<Option<(i64, f64)>>,
        pub on_done: RefCell<Option<OnDone>>,
        pub fallback: RefCell<Option<glib::SourceId>>,
    }

    impl Default for Spring {
        fn default() -> Self {
            Spring {
                progress: Cell::new(1.0),
                velocity: Cell::new(0.0),
                target: Cell::new(1.0),
                motion: Cell::new(Motion::PANEL),
                origin: Cell::new((0.0, 0.0)),
                last_frame: Cell::new(0),
                start_at: Cell::new(0),
                delay_us: Cell::new(0),
                ticking: Cell::new(false),
                closing: Cell::new(None),
                on_done: RefCell::new(None),
                fallback: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Spring {
        const NAME: &'static str = "BarAnchorSpring";
        type Type = super::Spring;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for Spring {
        fn dispose(&self) {
            self.cancel_fallback();
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Spring {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let p = self.progress.get();
            if (p - 1.0).abs() < 1e-4 {
                self.parent_snapshot(snapshot);
                return;
            }
            let m = self.motion.get();
            let opacity = (p * 1.7).clamp(0.0, 1.0);
            if opacity <= 0.001 {
                return;
            }
            let (dx, dy) = ((1.0 - p) * m.from_dx, (1.0 - p) * m.from_dy);
            snapshot.save();
            snapshot.translate(&Point::new(dx as f32, dy as f32));
            let clip = (m.from_reveal < 1.0).then(|| self.reveal(m.from_reveal, p));
            if let Some(c) = &clip {
                snapshot.push_rounded_clip(c);
            }
            snapshot.push_opacity(opacity);
            self.parent_snapshot(snapshot);
            snapshot.pop();
            if clip.is_some() {
                snapshot.pop();
            }
            snapshot.restore();
        }
    }

    impl Spring {
        pub(super) fn cancel_fallback(&self) {
            if let Some(id) = self.fallback.borrow_mut().take() {
                id.remove();
            }
        }

        /// The part of the child that shows at progress `p`: the rectangle it
        /// would cover scaled around the origin, so it opens out of the click
        /// point. The shadow comes in as it finishes.
        fn reveal(&self, from: f64, p: f64) -> RoundedRect {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            let (ox, oy) = self.origin.get();
            let (ox, oy) = (ox as f32, oy as f32);
            let s = (from + (1.0 - from) * p).clamp(0.0, 1.0) as f32;
            let k = ((s as f64 - from) / (1.0 - from)).clamp(0.0, 1.0) as f32;
            let pad = SHADOW * k * k;
            let rect = Rect::new(
                ox - ox * s - pad,
                oy - oy * s - pad,
                w * s + 2.0 * pad,
                h * s + 2.0 * pad,
            );
            RoundedRect::from_rect(rect, RADIUS + pad)
        }
    }
}

glib::wrapper! {
    pub struct Spring(ObjectSubclass<imp::Spring>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Spring {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// Whether GTK's `gtk-enable-animations` is on. Every motion here follows it.
pub fn animations_enabled() -> bool {
    gtk::Settings::default()
        .map(|s| s.is_gtk_enable_animations())
        .unwrap_or(true)
}

impl Spring {
    pub fn new(child: &impl IsA<gtk::Widget>, motion: Motion) -> Spring {
        let s = Spring::default();
        child.set_parent(&s);
        s.imp().motion.set(motion);
        s
    }

    /// Where the reveal opens from, in the child's coordinates. The stage
    /// hands it over each time it places the panel (`Stage::connect_placed`).
    pub fn set_origin(&self, x: f64, y: f64) {
        self.imp().origin.set((x, y));
    }

    pub fn set_motion(&self, m: Motion) {
        self.imp().motion.set(m);
    }

    /// Whether it is still moving.
    pub fn moving(&self) -> bool {
        self.imp().ticking.get()
    }

    /// Runs the open motion from nothing, optionally after a delay.
    pub fn play_in(&self, delay_ms: u32) {
        let imp = self.imp();
        imp.cancel_fallback();
        imp.on_done.borrow_mut().take();
        if !animations_enabled() {
            imp.closing.set(None);
            imp.progress.set(1.0);
            self.queue_draw();
            return;
        }
        imp.closing.set(None);
        imp.progress.set(0.0);
        imp.velocity.set(0.0);
        imp.target.set(1.0);
        imp.last_frame.set(0);
        imp.start_at.set(0);
        imp.delay_us.set(delay_ms as i64 * 1000);
        self.queue_draw();
        self.ensure_ticking();
    }

    /// Runs a quick ease out, then calls `done`.
    pub fn play_out(&self, done: impl Fn() + 'static) {
        let imp = self.imp();
        imp.cancel_fallback();
        if !animations_enabled() {
            imp.on_done.borrow_mut().take();
            imp.progress.set(1.0);
            done();
            return;
        }
        *imp.on_done.borrow_mut() = Some(Box::new(done));
        imp.closing.set(Some((0, imp.progress.get())));
        self.ensure_ticking();
        // Without frame callbacks (outputs asleep, surface occluded) the
        // ease never runs; finish anyway so the drawer always closes.
        let weak = self.downgrade();
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
            let Some(w) = weak.upgrade() else { return };
            let imp = w.imp();
            // Already firing; clear handle without calling remove().
            imp.fallback.borrow_mut().take();
            let pending = imp.on_done.borrow_mut().take();
            if let Some(done) = pending {
                imp.closing.set(None);
                imp.progress.set(1.0);
                imp.velocity.set(0.0);
                imp.target.set(1.0);
                done();
            }
        });
        *imp.fallback.borrow_mut() = Some(id);
    }

    /// Jumps to the end of whatever motion is running.
    pub fn settle(&self) {
        let imp = self.imp();
        imp.cancel_fallback();
        imp.on_done.borrow_mut().take();
        imp.progress.set(1.0);
        imp.velocity.set(0.0);
        imp.closing.set(None);
        self.queue_draw();
    }

    fn ensure_ticking(&self) {
        let imp = self.imp();
        if imp.ticking.get() {
            return;
        }
        imp.ticking.set(true);
        self.add_tick_callback(|w, clock| {
            let imp = w.imp();
            let t = clock.frame_time();
            if imp.start_at.get() == 0 {
                imp.start_at.set(t + imp.delay_us.get());
            }
            if let Some((start, from)) = imp.closing.get() {
                let start = if start == 0 {
                    imp.closing.set(Some((t, from)));
                    t
                } else {
                    start
                };
                let k = ((t - start) as f64 / 170_000.0).clamp(0.0, 1.0);
                let eased = k * k;
                imp.progress.set(from * (1.0 - eased));
                w.queue_draw();
                if k >= 1.0 {
                    imp.closing.set(None);
                    imp.ticking.set(false);
                    imp.cancel_fallback();
                    if let Some(done) = imp.on_done.borrow_mut().take() {
                        done();
                    }
                    return glib::ControlFlow::Break;
                }
                return glib::ControlFlow::Continue;
            }
            if imp.progress.get() >= 1.0 && imp.target.get() >= 1.0 && imp.velocity.get() == 0.0 {
                // Settled meanwhile (`settle`, or a cancelled close).
                imp.ticking.set(false);
                return glib::ControlFlow::Break;
            }
            if t < imp.start_at.get() {
                imp.last_frame.set(t);
                return glib::ControlFlow::Continue;
            }
            let last = imp.last_frame.get();
            let dt = if last == 0 {
                1.0 / 60.0
            } else {
                ((t - last) as f64 / 1e6).clamp(0.0, 0.05)
            };
            imp.last_frame.set(t);
            let m = imp.motion.get();
            let (mut x, mut v) = (imp.progress.get(), imp.velocity.get());
            // Integrate in small steps so a dropped frame cannot blow up.
            let steps = ((dt / 0.004).ceil() as usize).max(1);
            let h = dt / steps as f64;
            for _ in 0..steps {
                let a = -m.stiffness * (x - imp.target.get()) - m.damping * v;
                v += a * h;
                x += v * h;
            }
            imp.progress.set(x);
            imp.velocity.set(v);
            w.queue_draw();
            if (x - imp.target.get()).abs() < 0.0015 && v.abs() < 0.01 {
                imp.progress.set(imp.target.get());
                imp.velocity.set(0.0);
                imp.ticking.set(false);
                w.queue_draw();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_comes_from_the_bar() {
        use crate::Edge;
        let m = |e| Motion::PANEL.from_bar(Some(e));
        assert_eq!(
            (m(Edge::Bottom).from_dx, m(Edge::Bottom).from_dy),
            (0.0, 26.0)
        );
        assert_eq!((m(Edge::Top).from_dx, m(Edge::Top).from_dy), (0.0, -26.0));
        assert_eq!((m(Edge::Left).from_dx, m(Edge::Left).from_dy), (-26.0, 0.0));
        assert_eq!(
            (m(Edge::Right).from_dx, m(Edge::Right).from_dy),
            (26.0, 0.0)
        );
        assert_eq!(m(Edge::Top).from_bar(Some(Edge::Bottom)).from_dy, 26.0);
    }

    #[test]
    fn rows_follow_the_panel_and_stop_spreading() {
        assert!(stagger(0) > 0);
        assert!(stagger(1) > stagger(0));
        assert_eq!(stagger(24), stagger(200));
    }

    /// Every transform in `node`'s tree.
    fn transforms(node: &gtk::gsk::RenderNode, out: &mut Vec<gtk::gsk::TransformCategory>) {
        use gtk::gsk::{
            ContainerNode, OpacityNode, RenderNodeType, RoundedClipNode, TransformNode,
        };
        match node.node_type() {
            RenderNodeType::TransformNode => {
                let n = node.downcast_ref::<TransformNode>().unwrap();
                out.push(n.transform().category());
                transforms(&n.child(), out);
            }
            RenderNodeType::ContainerNode => {
                let n = node.downcast_ref::<ContainerNode>().unwrap();
                for i in 0..n.n_children() {
                    transforms(&n.child(i), out);
                }
            }
            RenderNodeType::OpacityNode => {
                transforms(&node.downcast_ref::<OpacityNode>().unwrap().child(), out)
            }
            RenderNodeType::RoundedClipNode => transforms(
                &node.downcast_ref::<RoundedClipNode>().unwrap().child(),
                out,
            ),
            _ => {}
        }
    }

    /// The guard on the whole point of this module: an opening drawer never
    /// draws anything scaled. Needs a display; skips without one.
    #[test]
    fn opening_never_scales() {
        if gtk::init().is_err() {
            // CI sets it: there the guard must run, not skip.
            assert!(
                std::env::var_os("BAR_ANCHOR_REQUIRE_DISPLAY").is_none(),
                "no display for the motion guard"
            );
            eprintln!("skipped: no display");
            return;
        }
        let window = gtk::Window::new();
        let label = gtk::Label::new(Some("text that must not be rescaled"));
        for motion in [Motion::PANEL, Motion::ROW, Motion::NUDGE] {
            let spring = Spring::new(&label, motion);
            window.set_child(Some(&spring));
            window.present();
            let _ = spring.measure(gtk::Orientation::Horizontal, -1);
            spring.allocate(300, 240, -1, None);
            spring.set_origin(120.0, 260.0);
            let mut seen = vec![];
            for p in [0.1, 0.35, 0.6, 0.9, 1.04] {
                spring.imp().progress.set(p);
                let snap = gtk::Snapshot::new();
                WidgetImpl::snapshot(spring.imp(), &snap);
                if let Some(node) = snap.to_node() {
                    transforms(&node, &mut seen);
                }
            }
            assert!(!seen.is_empty(), "{motion:?} drew nothing to check");
            for c in seen {
                assert!(
                    matches!(
                        c,
                        gtk::gsk::TransformCategory::Identity
                            | gtk::gsk::TransformCategory::_2dTranslate
                    ),
                    "{motion:?} draws with a {c:?} transform: text would be rescaled"
                );
            }
            window.set_child(None::<&gtk::Widget>);
            label.unparent();
        }
        window.destroy();
    }
}
