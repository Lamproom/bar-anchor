//! One keyboard convention for every drawer, so a key does the same thing
//! whichever drawer is open.
//!
//! - **Esc** steps back one level: out of a menu, a detail page, a filter
//!   with text in it. With nothing to step back from, it closes the drawer.
//! - **Tab** and **Shift+Tab** go to the next and the previous tab, and
//!   **1** to **9** (the keypad's too) go to a tab by its place, in every
//!   drawer that has tabs. Tab does not walk the focus through buttons.
//! - **/** focuses the filter, in drawers that have one.
//! - **Letters** are each app's own actions. They never fire with Ctrl, Alt,
//!   Super, Meta or Hyper held: those chords pass through to GTK, so Ctrl+R
//!   is not r. Holding a letter acts once; its repeats do nothing.
//! - Keys are taken in the capture phase, before a focused button or entry
//!   can eat them. While a text entry has focus, plain letters, digits,
//!   space and `/` go to the entry; Esc, Tab, Enter and the arrows still
//!   reach the drawer.
//! - Keys held when the window loses the keyboard are forgotten, since their
//!   release is never heard of.
//!
//! [`attach`] enforces the parts that need no knowledge of the app (chords,
//! repeats, typing in an entry) and hands the rest over as a [`Press`].
//! [`Press::nav`] turns the shared keys into a [`Nav`]; the app does the
//! rest. Footers list keys with [`hints`].

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// Whether these modifiers make a chord that belongs to someone else (GTK,
/// the compositor), never a drawer's letter. Shift is not one: Shift+letter
/// is a variant of the letter.
pub fn chord(mods: gdk::ModifierType) -> bool {
    use gdk::ModifierType as M;
    mods.intersects(M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK | M::META_MASK | M::HYPER_MASK)
}

/// The keys that are down, by hardware key code, so a held key's repeats
/// can be told from new presses. A code, not a letter: Shift going up while
/// a key is held does not make it a new key.
#[derive(Debug, Default)]
pub struct Held(HashSet<u32>);

impl Held {
    /// True when the key was up until now.
    pub fn down(&mut self, code: u32) -> bool {
        self.0.insert(code)
    }

    pub fn up(&mut self, code: u32) {
        self.0.remove(&code);
    }

    /// Forgets every key, as when the window loses the keyboard.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_down(&self, code: u32) -> bool {
        self.0.contains(&code)
    }
}

/// A shared key's meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    /// Esc with nothing to step back from: close the drawer.
    Close,
    /// Esc: step back one level.
    Back,
    /// A digit: the tab at this place among those that show, from 0.
    Tab(usize),
    NextTab,
    PrevTab,
    /// `/`: focus the filter.
    Filter,
}

/// What the drawer has right now, for [`nav`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NavKeys {
    /// How many tabs show. 0 for a drawer without tabs.
    pub tabs: usize,
    /// It has a filter for `/` to focus.
    pub filter: bool,
    /// Something is open that Esc would step back from (a menu, a detail
    /// page, a filter with focus or text).
    pub nested: bool,
    /// A text entry has the focus.
    pub typing: bool,
}

/// What a shared key means, if it is one. Chords mean nothing here.
pub fn nav(key: gdk::Key, mods: gdk::ModifierType, keys: &NavKeys) -> Option<Nav> {
    if chord(mods) {
        return None;
    }
    let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
    match key {
        gdk::Key::Escape => Some(if keys.nested { Nav::Back } else { Nav::Close }),
        gdk::Key::ISO_Left_Tab if keys.tabs > 0 => Some(Nav::PrevTab),
        gdk::Key::Tab | gdk::Key::KP_Tab if keys.tabs > 0 => {
            Some(if shift { Nav::PrevTab } else { Nav::NextTab })
        }
        _ if keys.typing => None,
        gdk::Key::slash | gdk::Key::KP_Divide if keys.filter => Some(Nav::Filter),
        _ => digit(key)
            .filter(|n| (1..=keys.tabs).contains(n))
            .map(|n| Nav::Tab(n - 1)),
    }
}

/// 1 to 9 from the top row or the keypad.
fn digit(key: gdk::Key) -> Option<usize> {
    use gdk::Key as K;
    let n = match key {
        K::_1 | K::KP_1 => 1,
        K::_2 | K::KP_2 => 2,
        K::_3 | K::KP_3 => 3,
        K::_4 | K::KP_4 => 4,
        K::_5 | K::KP_5 => 5,
        K::_6 | K::KP_6 => 6,
        K::_7 | K::KP_7 => 7,
        K::_8 | K::KP_8 => 8,
        K::_9 | K::KP_9 => 9,
        _ => return None,
    };
    Some(n)
}

/// The text a key types, if it types any.
fn typed(key: gdk::Key) -> Option<char> {
    key.to_unicode().filter(|c| !c.is_control())
}

fn is_modifier(key: gdk::Key) -> bool {
    use gdk::Key as K;
    matches!(
        key,
        K::Shift_L
            | K::Shift_R
            | K::Control_L
            | K::Control_R
            | K::Alt_L
            | K::Alt_R
            | K::Super_L
            | K::Super_R
            | K::Meta_L
            | K::Meta_R
            | K::Hyper_L
            | K::Hyper_R
            | K::ISO_Level3_Shift
            | K::ISO_Level5_Shift
            | K::Caps_Lock
            | K::Num_Lock
    )
}

/// What [`attach`] does with a key before the app sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// GTK has it: a chord, a modifier, typing in an entry.
    Pass,
    /// Nobody has it: a letter's repeat.
    Drop,
    /// The app has it.
    App,
}

fn gate(key: gdk::Key, mods: gdk::ModifierType, fresh: bool, in_entry: bool) -> Gate {
    if is_modifier(key) || chord(mods) {
        return Gate::Pass;
    }
    match typed(key) {
        Some(_) if in_entry => Gate::Pass,
        Some(_) if !fresh => Gate::Drop,
        _ => Gate::App,
    }
}

/// A key press, for the app. Letters, digits and space arrive only when
/// fresh and with no entry focused; other keys (Enter, the arrows, Esc)
/// arrive repeated too, so an app checks `fresh` for an Enter that acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Press {
    pub key: gdk::Key,
    /// The hardware key code: what [`Held`] and a hold-to-confirm match.
    pub code: u32,
    pub mods: gdk::ModifierType,
    /// The first press, not a repeat of a held key.
    pub fresh: bool,
    /// A text entry has the focus.
    pub in_entry: bool,
}

impl Press {
    /// What the key means in the shared convention. Only a fresh press
    /// means anything: holding Tab does not spin through the tabs. `typing`
    /// in `keys` is taken from the press.
    pub fn nav(&self, keys: NavKeys) -> Option<Nav> {
        if !self.fresh {
            return None;
        }
        nav(
            self.key,
            self.mods,
            &NavKeys {
                typing: self.in_entry,
                ..keys
            },
        )
    }

    /// The character the key types, in lower case: `r` for both r and
    /// Shift+R ([`shift`](Press::shift) tells them apart).
    pub fn letter(&self) -> Option<char> {
        typed(self.key.to_lower())
    }

    pub fn shift(&self) -> bool {
        self.mods.contains(gdk::ModifierType::SHIFT_MASK)
    }

    /// Whether this key is Return, keypad Enter, or ISO Enter.
    pub fn is_enter(&self) -> bool {
        is_enter(self.key)
    }

    /// Whether Return, keypad Enter, or ISO Enter belongs to the focused text
    /// entry or activatable control instead of a drawer-level primary action.
    pub fn yields_enter(&self, window: &impl IsA<gtk::Window>) -> bool {
        self.is_enter() && (self.in_entry || activatable_focused(window))
    }
}

/// Whether `key` is Return, keypad Enter, or ISO Enter.
pub fn is_enter(key: gdk::Key) -> bool {
    matches!(
        key,
        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter
    )
}

/// Whether `widget` (or an ancestor) is a GTK control that handles Enter itself.
pub fn is_activatable(widget: &impl IsA<gtk::Widget>) -> bool {
    let w: &gtk::Widget = widget.as_ref();
    w.is::<gtk::Button>()
        || w.is::<gtk::MenuButton>()
        || w.is::<gtk::Expander>()
        || w.is::<gtk::Switch>()
        || w.is::<gtk::CheckButton>()
        || w.is::<gtk::DropDown>()
        || w.ancestor(gtk::Button::static_type()).is_some()
        || w.ancestor(gtk::MenuButton::static_type()).is_some()
        || w.ancestor(gtk::Expander::static_type()).is_some()
        || w.ancestor(gtk::Switch::static_type()).is_some()
        || w.ancestor(gtk::CheckButton::static_type()).is_some()
        || w.ancestor(gtk::DropDown::static_type()).is_some()
}

/// Whether `window`'s focused widget handles Enter itself.
pub fn activatable_focused(window: &impl IsA<gtk::Window>) -> bool {
    GtkWindowExt::focus(window.as_ref()).is_some_and(|w| is_activatable(&w))
}

type OnRelease = Rc<dyn Fn(u32)>;
type OnInactive = Rc<dyn Fn()>;

#[derive(Default)]
struct KeysInner {
    held: RefCell<Held>,
    chords: RefCell<Option<OnChord>>,
    released: RefCell<Vec<OnRelease>>,
    inactive: RefCell<Vec<OnInactive>>,
}

type OnChord = Rc<dyn Fn(Press) -> glib::Propagation>;

/// The drawer's keyboard, from [`attach`].
#[derive(Clone)]
pub struct Keys {
    controller: gtk::EventControllerKey,
    inner: Rc<KeysInner>,
}

impl Keys {
    pub fn controller(&self) -> &gtk::EventControllerKey {
        &self.controller
    }

    /// Calls `f` with the code of each key that goes up, as a hold to
    /// confirm needs.
    pub fn connect_released(&self, f: impl Fn(u32) + 'static) {
        self.inner.released.borrow_mut().push(Rc::new(f));
    }

    /// Calls `f` when the window loses the keyboard, after the held keys are
    /// forgotten: a hold in progress should let go.
    pub fn connect_inactive(&self, f: impl Fn() + 'static) {
        self.inner.inactive.borrow_mut().push(Rc::new(f));
    }

    /// Hands the app's own chords (Ctrl+C to copy, Ctrl+L to clear) to `f`
    /// instead of GTK: fresh presses only, never while typing in an entry.
    /// Return `Proceed` for a chord the app does not use.
    pub fn connect_chords(&self, f: impl Fn(Press) -> glib::Propagation + 'static) {
        *self.inner.chords.borrow_mut() = Some(Rc::new(f));
    }

    /// Whether the key with this code is down.
    pub fn is_down(&self, code: u32) -> bool {
        self.inner.held.borrow().is_down(code)
    }
}

/// Whether the focus is in something that takes text.
fn typing_in(window: &gtk::Window) -> bool {
    GtkWindowExt::focus(window).is_some_and(|w| w.is::<gtk::Editable>() || w.is::<gtk::TextView>())
}

/// Takes the window's keys in the capture phase and hands each press that
/// is the app's to `f`, which returns `Stop` when it used the key. Chords
/// and modifiers pass on to GTK without reaching `f`; so do keys that type
/// into a focused entry. A letter's repeats are dropped.
pub fn attach(
    window: &impl IsA<gtk::Window>,
    f: impl Fn(Press) -> glib::Propagation + 'static,
) -> Keys {
    let window: &gtk::Window = window.as_ref();
    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    let inner = Rc::new(KeysInner::default());

    let i = inner.clone();
    let win = window.downgrade();
    controller.connect_key_pressed(move |_, key, code, mods| {
        let fresh = i.held.borrow_mut().down(code);
        let in_entry = win.upgrade().is_some_and(|w| typing_in(&w));
        match gate(key, mods, fresh, in_entry) {
            Gate::Pass if chord(mods) && !is_modifier(key) && fresh && !in_entry => {
                let handler = i.chords.borrow().clone();
                match handler {
                    Some(h) => h(Press {
                        key,
                        code,
                        mods,
                        fresh,
                        in_entry,
                    }),
                    None => glib::Propagation::Proceed,
                }
            }
            Gate::Pass => glib::Propagation::Proceed,
            Gate::Drop => glib::Propagation::Stop,
            Gate::App => f(Press {
                key,
                code,
                mods,
                fresh,
                in_entry,
            }),
        }
    });

    let i = inner.clone();
    controller.connect_key_released(move |_, _, code, _| {
        i.held.borrow_mut().up(code);
        let handlers: Vec<_> = i.released.borrow().clone();
        for h in handlers {
            h(code);
        }
    });
    window.add_controller(controller.clone());

    let i = inner.clone();
    window.connect_is_active_notify(move |w| {
        if w.is_active() {
            return;
        }
        i.held.borrow_mut().clear();
        let handlers: Vec<_> = i.inactive.borrow().clone();
        for h in handlers {
            h();
        }
    });

    Keys { controller, inner }
}

/// A footer's key list: `1-4 tabs · Esc close`.
pub fn hints(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, what)| format!("{k} {what}"))
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gdk::Key as K;
    use gdk::ModifierType as M;

    const PLAIN: M = M::empty();
    const PAGE: NavKeys = NavKeys {
        tabs: 4,
        filter: true,
        nested: false,
        typing: false,
    };

    #[test]
    fn chords_are_for_someone_else() {
        for m in [
            M::CONTROL_MASK,
            M::ALT_MASK,
            M::SUPER_MASK,
            M::META_MASK,
            M::HYPER_MASK,
        ] {
            assert!(chord(m));
            assert!(chord(m | M::SHIFT_MASK));
            for k in [K::r, K::Escape, K::Tab, K::_1, K::slash] {
                assert_eq!(nav(k, m, &PAGE), None, "{m:?} {k:?}");
                assert_eq!(gate(k, m, true, false), Gate::Pass);
            }
        }
        assert!(!chord(PLAIN));
        assert!(!chord(M::SHIFT_MASK | M::LOCK_MASK));
    }

    #[test]
    fn esc_steps_back_then_closes() {
        assert_eq!(nav(K::Escape, PLAIN, &PAGE), Some(Nav::Close));
        let nested = NavKeys {
            nested: true,
            ..PAGE
        };
        assert_eq!(nav(K::Escape, PLAIN, &nested), Some(Nav::Back));
        let typing = NavKeys {
            typing: true,
            ..nested
        };
        assert_eq!(nav(K::Escape, PLAIN, &typing), Some(Nav::Back));
        assert_eq!(nav(K::Escape, PLAIN, &NavKeys::default()), Some(Nav::Close));
    }

    #[test]
    fn tab_and_digits_switch_tabs() {
        assert_eq!(nav(K::Tab, PLAIN, &PAGE), Some(Nav::NextTab));
        assert_eq!(nav(K::Tab, M::SHIFT_MASK, &PAGE), Some(Nav::PrevTab));
        assert_eq!(
            nav(K::ISO_Left_Tab, M::SHIFT_MASK, &PAGE),
            Some(Nav::PrevTab)
        );
        assert_eq!(nav(K::_1, PLAIN, &PAGE), Some(Nav::Tab(0)));
        assert_eq!(nav(K::KP_4, PLAIN, &PAGE), Some(Nav::Tab(3)));
        // Past the last tab, and 0, are the app's.
        assert_eq!(nav(K::_5, PLAIN, &PAGE), None);
        assert_eq!(nav(K::_0, PLAIN, &PAGE), None);
        // Shift+1 is "!".
        assert_eq!(nav(K::exclam, M::SHIFT_MASK, &PAGE), None);
        // No tabs: Tab is GTK's.
        let none = NavKeys::default();
        assert_eq!(nav(K::Tab, PLAIN, &none), None);
        assert_eq!(nav(K::_1, PLAIN, &none), None);
        // Typing: Tab still moves, digits are text.
        let typing = NavKeys {
            typing: true,
            ..PAGE
        };
        assert_eq!(nav(K::Tab, PLAIN, &typing), Some(Nav::NextTab));
        assert_eq!(nav(K::_1, PLAIN, &typing), None);
    }

    #[test]
    fn slash_focuses_a_filter_that_exists() {
        assert_eq!(nav(K::slash, PLAIN, &PAGE), Some(Nav::Filter));
        assert_eq!(nav(K::KP_Divide, PLAIN, &PAGE), Some(Nav::Filter));
        let no_filter = NavKeys {
            filter: false,
            ..PAGE
        };
        assert_eq!(nav(K::slash, PLAIN, &no_filter), None);
        let typing = NavKeys {
            typing: true,
            ..PAGE
        };
        assert_eq!(nav(K::slash, PLAIN, &typing), None);
    }

    #[test]
    fn letters_act_once_and_type_into_entries() {
        assert_eq!(gate(K::r, PLAIN, true, false), Gate::App);
        assert_eq!(gate(K::r, PLAIN, false, false), Gate::Drop);
        assert_eq!(gate(K::R, M::SHIFT_MASK, false, false), Gate::Drop);
        assert_eq!(gate(K::space, PLAIN, false, false), Gate::Drop);
        assert_eq!(gate(K::r, PLAIN, true, true), Gate::Pass);
        assert_eq!(gate(K::r, PLAIN, false, true), Gate::Pass);
        assert_eq!(gate(K::slash, PLAIN, true, true), Gate::Pass);
        // Keys that type nothing reach the app, repeats and all.
        for k in [K::Escape, K::Tab, K::Return, K::Down, K::Page_Down] {
            assert_eq!(gate(k, PLAIN, true, true), Gate::App, "{k:?}");
            assert_eq!(gate(k, PLAIN, false, false), Gate::App, "{k:?}");
        }
        for k in [K::Shift_L, K::Control_R, K::Super_L, K::Caps_Lock] {
            assert_eq!(gate(k, PLAIN, true, false), Gate::Pass);
        }
    }

    #[test]
    fn a_press_navigates_only_when_fresh() {
        let p = Press {
            key: K::Tab,
            code: 23,
            mods: PLAIN,
            fresh: true,
            in_entry: false,
        };
        assert_eq!(p.nav(PAGE), Some(Nav::NextTab));
        assert_eq!(Press { fresh: false, ..p }.nav(PAGE), None);
        let digit = Press {
            key: K::_2,
            in_entry: true,
            ..p
        };
        assert_eq!(digit.nav(PAGE), None);
        let r = Press {
            key: K::R,
            mods: M::SHIFT_MASK,
            ..p
        };
        assert_eq!(r.letter(), Some('r'));
        assert!(r.shift());
        assert_eq!(
            Press {
                key: K::Escape,
                ..p
            }
            .letter(),
            None
        );
    }

    #[test]
    fn a_held_key_is_fresh_once() {
        let mut h = Held::default();
        assert!(h.down(38));
        assert!(!h.down(38));
        assert!(h.is_down(38));
        h.up(38);
        assert!(h.down(38));
        h.clear();
        assert!(h.down(38));
    }

    #[test]
    fn hints_read_as_a_line() {
        assert_eq!(
            hints(&[("1-4", "tabs"), ("Esc", "close")]),
            "1-4 tabs \u{b7} Esc close"
        );
        assert_eq!(hints(&[]), "");
    }

    #[test]
    fn enter_keys_are_recognized() {
        assert!(is_enter(K::Return));
        assert!(is_enter(K::KP_Enter));
        assert!(is_enter(K::ISO_Enter));
        assert!(!is_enter(K::space));
        let p = Press {
            key: K::Return,
            code: 36,
            mods: PLAIN,
            fresh: true,
            in_entry: false,
        };
        assert!(p.is_enter());
        assert!(!Press { key: K::r, ..p }.is_enter());
    }

    pub(crate) fn test_keys_on_display() {
        let win = gtk::Window::new();
        let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let btn = gtk::Button::with_label("Go");
        let menu_btn = gtk::MenuButton::new();
        let expander = gtk::Expander::new(Some("More"));
        let sw = gtk::Switch::new();
        let chk = gtk::CheckButton::with_label("Auto");
        let tog = gtk::ToggleButton::with_label("Pin");
        let dd = gtk::DropDown::from_strings(&["WPA2", "WPA3"]);
        let entry = gtk::Entry::new();
        let lbl = gtk::Label::new(Some("Plain"));
        lbl.set_focusable(true);

        for w in [
            btn.clone().upcast::<gtk::Widget>(),
            menu_btn.clone().upcast(),
            expander.clone().upcast(),
            sw.clone().upcast(),
            chk.clone().upcast(),
            tog.clone().upcast(),
            dd.clone().upcast(),
            entry.clone().upcast(),
            lbl.clone().upcast(),
        ] {
            col.append(&w);
        }
        win.set_child(Some(&col));
        let enter = Press {
            key: K::Return,
            code: 36,
            mods: PLAIN,
            fresh: true,
            in_entry: false,
        };
        let kp_enter = Press {
            key: K::KP_Enter,
            code: 104,
            ..enter
        };
        let iso_enter = Press {
            key: K::ISO_Enter,
            code: 36,
            ..enter
        };
        let other = Press {
            key: K::r,
            code: 27,
            ..enter
        };

        for (name, w) in [
            ("Button", btn.upcast::<gtk::Widget>()),
            ("MenuButton", menu_btn.upcast()),
            ("Expander", expander.upcast()),
            ("Switch", sw.upcast()),
            ("CheckButton", chk.upcast()),
            ("ToggleButton", tog.upcast()),
            ("DropDown", dd.upcast()),
        ] {
            assert!(is_activatable(&w), "{name} should be activatable");
            GtkWindowExt::set_focus(&win, Some(&w));
            assert!(activatable_focused(&win), "{name} focus check");
            assert!(enter.yields_enter(&win), "{name} must yield Return");
            assert!(kp_enter.yields_enter(&win), "{name} must yield KP_Enter");
            assert!(iso_enter.yields_enter(&win), "{name} must yield ISO_Enter");
            assert!(!other.yields_enter(&win), "{name} must not yield r");
        }

        // Entry relies on in_entry = true (as set by typing_in).
        assert!(!is_activatable(&entry));
        GtkWindowExt::set_focus(&win, Some(&entry));
        assert!(typing_in(&win));
        assert!(
            Press {
                in_entry: true,
                ..enter
            }
            .yields_enter(&win)
        );
        assert!(!other.yields_enter(&win));

        // Plain focusable label does not swallow Enter.
        assert!(!is_activatable(&lbl));
        GtkWindowExt::set_focus(&win, Some(&lbl));
        assert!(!activatable_focused(&win));
        assert!(!enter.yields_enter(&win));

        win.destroy();
    }
}
