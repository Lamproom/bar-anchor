//! Shared Wayland virtual-keyboard paste chord helpers
//! (`zwp-virtual-keyboard-v1`).

use std::fmt;

/// Error returned by [`paste_chord`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasteError {
    /// Failed before any key press was emitted; callers may safely fall back
    /// to another paste tool without double-pasting.
    Unavailable(String),
    /// Failed after key presses may already have been emitted; callers should
    /// not fall back blindly.
    SendFailed(String),
}

impl fmt::Display for PasteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "unavailable: {msg}"),
            Self::SendFailed(msg) => write!(f, "send failed: {msg}"),
        }
    }
}

impl std::error::Error for PasteError {}

/// Returns true when `app_id` matches any configured terminal class
/// (case-insensitive, trimmed).
pub fn is_terminal_class(app_id: &str, terminal_classes: &[String]) -> bool {
    let want = app_id.trim();
    if want.is_empty() {
        return false;
    }
    terminal_classes.iter().any(|c| {
        let c = c.trim();
        !c.is_empty() && c.eq_ignore_ascii_case(want)
    })
}

/// Returns the focused window's app ID via [`crate::active_window`], if known.
pub fn focused_app() -> Option<String> {
    let win = crate::active_window().ok().flatten()?;
    let id = win.app_id.trim();
    if !id.is_empty() {
        return Some(id.to_string());
    }
    let init = win.initial_app_id.trim();
    (!init.is_empty()).then(|| init.to_string())
}

#[cfg(all(target_os = "linux", feature = "paste"))]
mod linux {
    use super::PasteError;
    use crate::wayland::{connect_wayland, roundtrip_timeout};
    use std::io::Write;
    use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
    use std::time::{Duration, Instant};
    use wayland_client::protocol::{wl_callback, wl_registry, wl_seat};
    use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
    use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
        zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
        zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
    };

    /// NUL-terminated minimal XKB keymap covering Left Ctrl, Left Shift, and `v`/`V`.
    pub const KEYMAP: &[u8] = b"\
xkb_keymap {\n\
  xkb_keycodes \"evdev\" {\n\
    minimum = 8;\n\
    maximum = 255;\n\
    <LCTL> = 37;\n\
    <LFSH> = 50;\n\
    <AB04> = 55;\n\
  };\n\
  xkb_types \"minimal\" {\n\
    type \"ONE_LEVEL\" {\n\
      modifiers = none;\n\
      level_name[Level1] = \"Any\";\n\
    };\n\
    type \"TWO_LEVEL\" {\n\
      modifiers = Shift;\n\
      map[Shift] = Level2;\n\
      level_name[Level1] = \"Base\";\n\
      level_name[Level2] = \"Shift\";\n\
    };\n\
  };\n\
  xkb_compatibility \"minimal\" {\n\
    interpret.useModMapMods = AnyLevel;\n\
    interpret.repeat = False;\n\
    interpret Shift_L+AnyOf(Shift+Lock) {\n\
      action = SetMods(modifiers=Shift);\n\
    };\n\
    interpret Control_L+AnyOf(Control) {\n\
      action = SetMods(modifiers=Control);\n\
    };\n\
  };\n\
  xkb_symbols \"minimal\" {\n\
    key <LCTL> { [ Control_L ] };\n\
    key <LFSH> { [ Shift_L ] };\n\
    key <AB04> { type = \"TWO_LEVEL\", [ v, V ] };\n\
    modifier_map Shift { <LFSH> };\n\
    modifier_map Control { <LCTL> };\n\
  };\n\
};\n\0";

    // Linux evdev keycodes (XKB keycodes in KEYMAP are evdev + 8).
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_LEFTSHIFT: u32 = 42;
    const KEY_V: u32 = 47;

    const MOD_SHIFT: u32 = 0x1;
    const MOD_CTRL: u32 = 0x4;

    const KEY_RELEASED: u32 = 0;
    const KEY_PRESSED: u32 = 1;

    const KEYMAP_FORMAT_XKB_V1: u32 = 1;
    const ROUNDTRIP_TIMEOUT: Duration = Duration::from_secs(2);
    const SETTLE_TIME: Duration = Duration::from_millis(20);

    struct PasteState {
        seat: Option<wl_seat::WlSeat>,
        mgr: Option<ZwpVirtualKeyboardManagerV1>,
        sync_done: bool,
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for PasteState {
        fn event(
            state: &mut Self,
            registry: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                name, interface, ..
            } = event
            {
                match interface.as_str() {
                    "wl_seat" if state.seat.is_none() => {
                        state.seat = Some(registry.bind::<wl_seat::WlSeat, _, _>(name, 1, qh, ()));
                    }
                    "zwp_virtual_keyboard_manager_v1" if state.mgr.is_none() => {
                        state.mgr = Some(registry.bind::<ZwpVirtualKeyboardManagerV1, _, _>(
                            name,
                            1,
                            qh,
                            (),
                        ));
                    }
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<wl_callback::WlCallback, ()> for PasteState {
        fn event(
            state: &mut Self,
            _: &wl_callback::WlCallback,
            event: wl_callback::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if matches!(event, wl_callback::Event::Done { .. }) {
                state.sync_done = true;
            }
        }
    }

    delegate_noop!(PasteState: ignore wl_seat::WlSeat);
    delegate_noop!(PasteState: ignore ZwpVirtualKeyboardManagerV1);
    delegate_noop!(PasteState: ignore ZwpVirtualKeyboardV1);

    fn make_keymap_fd() -> Result<OwnedFd, String> {
        // SAFETY: static NUL-terminated name and valid flags.
        let raw = unsafe {
            libc::memfd_create(
                c"bar-anchor-keymap".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if raw < 0 {
            return Err(format!("memfd_create: {}", std::io::Error::last_os_error()));
        }
        // SAFETY: `raw` is a fresh unique fd returned by `memfd_create`.
        let owned = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut file = std::fs::File::from(owned);
        file.write_all(KEYMAP)
            .map_err(|e| format!("keymap write: {e}"))?;
        // SAFETY: seeking our own memfd back to offset 0.
        if unsafe { libc::lseek(file.as_raw_fd(), 0, libc::SEEK_SET) } < 0 {
            return Err(format!("keymap seek: {}", std::io::Error::last_os_error()));
        }
        // Best-effort seal so the compositor maps immutable bytes.
        // SAFETY: `file` is a valid memfd created with `MFD_ALLOW_SEALING`.
        unsafe {
            libc::fcntl(
                file.as_raw_fd(),
                libc::F_ADD_SEALS,
                libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE,
            );
        }
        Ok(OwnedFd::from(file))
    }

    fn ms_since(start: Instant) -> u32 {
        start.elapsed().as_millis().min(u32::MAX as u128) as u32
    }

    /// Returns whether the Wayland compositor advertises `wl_seat` and
    /// `zwp_virtual_keyboard_manager_v1`.
    pub fn has_virtual_keyboard() -> Result<bool, String> {
        let conn = connect_wayland()?;
        let mut queue = conn.new_event_queue::<PasteState>();
        let qh = queue.handle();
        let _registry = conn.display().get_registry(&qh, ());
        let mut state = PasteState {
            seat: None,
            mgr: None,
            sync_done: false,
        };
        roundtrip_timeout(
            &conn,
            &mut queue,
            &mut state,
            |s| s.sync_done,
            |s| s.sync_done = false,
            ROUNDTRIP_TIMEOUT,
        )?;
        Ok(state.seat.is_some() && state.mgr.is_some())
    }

    /// Emits `Ctrl+Shift+V` (when `terminal` is true) or `Ctrl+V` over a
    /// dedicated short-lived Wayland connection.
    pub fn paste_chord(terminal: bool) -> Result<(), PasteError> {
        struct VkbdGuard<'a> {
            vkbd: &'a ZwpVirtualKeyboardV1,
            conn: &'a Connection,
            terminal: bool,
            keys_sent: bool,
            start: Instant,
        }
        impl Drop for VkbdGuard<'_> {
            fn drop(&mut self) {
                if self.keys_sent {
                    let t = ms_since(self.start);
                    self.vkbd.key(t, KEY_V, KEY_RELEASED);
                    if self.terminal {
                        self.vkbd.key(t, KEY_LEFTSHIFT, KEY_RELEASED);
                    }
                    self.vkbd.key(t, KEY_LEFTCTRL, KEY_RELEASED);
                    self.vkbd.modifiers(0, 0, 0, 0);
                }
                self.vkbd.destroy();
                let _ = self.conn.flush();
            }
        }

        let conn = connect_wayland().map_err(PasteError::Unavailable)?;
        let mut queue = conn.new_event_queue::<PasteState>();
        let qh = queue.handle();
        let _registry = conn.display().get_registry(&qh, ());
        let mut state = PasteState {
            seat: None,
            mgr: None,
            sync_done: false,
        };
        roundtrip_timeout(
            &conn,
            &mut queue,
            &mut state,
            |s| s.sync_done,
            |s| s.sync_done = false,
            ROUNDTRIP_TIMEOUT,
        )
        .map_err(PasteError::Unavailable)?;
        let seat = state
            .seat
            .clone()
            .ok_or_else(|| PasteError::Unavailable("Wayland compositor has no wl_seat".into()))?;
        let mgr = state.mgr.clone().ok_or_else(|| {
            PasteError::Unavailable(
                "Wayland compositor lacks zwp_virtual_keyboard_manager_v1".into(),
            )
        })?;
        let vkbd = mgr.create_virtual_keyboard(&seat, &qh, ());
        let start = Instant::now();
        let mut guard = VkbdGuard {
            vkbd: &vkbd,
            conn: &conn,
            terminal,
            keys_sent: false,
            start,
        };
        let keymap_fd = make_keymap_fd().map_err(PasteError::Unavailable)?;
        vkbd.keymap(KEYMAP_FORMAT_XKB_V1, keymap_fd.as_fd(), KEYMAP.len() as u32);
        roundtrip_timeout(
            &conn,
            &mut queue,
            &mut state,
            |s| s.sync_done,
            |s| s.sync_done = false,
            ROUNDTRIP_TIMEOUT,
        )
        .map_err(PasteError::Unavailable)?;
        drop(keymap_fd);

        let depressed = if terminal {
            MOD_CTRL | MOD_SHIFT
        } else {
            MOD_CTRL
        };
        guard.keys_sent = true;
        vkbd.key(ms_since(start), KEY_LEFTCTRL, KEY_PRESSED);
        if terminal {
            vkbd.key(ms_since(start), KEY_LEFTSHIFT, KEY_PRESSED);
        }
        vkbd.modifiers(depressed, 0, 0, 0);
        vkbd.key(ms_since(start), KEY_V, KEY_PRESSED);
        roundtrip_timeout(
            &conn,
            &mut queue,
            &mut state,
            |s| s.sync_done,
            |s| s.sync_done = false,
            ROUNDTRIP_TIMEOUT,
        )
        .map_err(PasteError::SendFailed)?;

        guard.keys_sent = false;
        vkbd.key(ms_since(start), KEY_V, KEY_RELEASED);
        if terminal {
            vkbd.key(ms_since(start), KEY_LEFTSHIFT, KEY_RELEASED);
        }
        vkbd.key(ms_since(start), KEY_LEFTCTRL, KEY_RELEASED);
        vkbd.modifiers(0, 0, 0, 0);
        roundtrip_timeout(
            &conn,
            &mut queue,
            &mut state,
            |s| s.sync_done,
            |s| s.sync_done = false,
            ROUNDTRIP_TIMEOUT,
        )
        .map_err(PasteError::SendFailed)?;

        std::thread::sleep(SETTLE_TIME);
        drop(guard);
        Ok(())
    }
}

#[cfg(all(target_os = "linux", feature = "paste"))]
pub use linux::{KEYMAP, has_virtual_keyboard, paste_chord};

#[cfg(not(all(target_os = "linux", feature = "paste")))]
pub fn has_virtual_keyboard() -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(all(target_os = "linux", feature = "paste")))]
pub fn paste_chord(_terminal: bool) -> Result<(), PasteError> {
    Err(PasteError::Unavailable(
        "virtual keyboard paste requires Linux with the paste feature".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_terminal_classes_case_insensitively() {
        let classes = vec![
            "kitty".into(),
            "Alacritty".into(),
            "com.mitchellh.ghostty".into(),
        ];
        assert!(is_terminal_class("kitty", &classes));
        assert!(is_terminal_class("KITTY", &classes));
        assert!(is_terminal_class("alacritty", &classes));
        assert!(is_terminal_class(" com.mitchellh.ghostty ", &classes));
        assert!(!is_terminal_class("firefox", &classes));
        assert!(!is_terminal_class("", &classes));
    }

    #[cfg(all(target_os = "linux", feature = "paste"))]
    #[test]
    fn keymap_is_nul_terminated_and_defines_paste_keys() {
        assert_eq!(KEYMAP.last().copied(), Some(0));
        let text = std::str::from_utf8(&KEYMAP[..KEYMAP.len() - 1]).unwrap();
        assert!(text.contains("<LCTL> = 37;"));
        assert!(text.contains("<LFSH> = 50;"));
        assert!(text.contains("<AB04> = 55;"));
        assert!(text.contains("[ Control_L ]"));
        assert!(text.contains("[ Shift_L ]"));
        assert!(text.contains("[ v, V ]"));
        assert!(text.contains("modifier_map Control { <LCTL> };"));
        assert!(text.contains("modifier_map Shift { <LFSH> };"));
    }
}
