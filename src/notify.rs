//! Shared Freedesktop `org.freedesktop.Notifications` D-Bus helpers.

/// Escapes Pango markup characters in a notification body string.
pub fn escape_markup(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Freedesktop notification urgency hint values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Urgency {
    Low = 0,
    #[default]
    Normal = 1,
    Critical = 2,
}

impl Urgency {
    /// Returns the Freedesktop `urgency` byte hint.
    pub fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Identifier returned by a successful `Notify` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// Unique D-Bus name of the notification daemon that accepted the call.
    pub sender: String,
    /// Server-assigned notification ID.
    pub id: u32,
}

/// Builder for a Freedesktop desktop notification.
#[derive(Debug, Clone)]
pub struct Notification<'a> {
    pub app_name: &'a str,
    pub replaces_id: u32,
    pub icon: &'a str,
    pub summary: &'a str,
    pub body: &'a str,
    pub actions: Vec<(&'a str, &'a str)>,
    pub urgency: Urgency,
    pub category: Option<&'a str>,
    pub desktop_entry: Option<&'a str>,
    pub timeout_ms: i32,
    pub escape_body: bool,
}

impl<'a> Notification<'a> {
    /// Creates a notification with normal urgency, escaped body text, and the
    /// server's default expiration timeout (`-1`).
    pub fn new(app_name: &'a str, summary: &'a str, body: &'a str) -> Self {
        Self {
            app_name,
            replaces_id: 0,
            icon: "",
            summary,
            body,
            actions: Vec::new(),
            urgency: Urgency::Normal,
            category: None,
            desktop_entry: None,
            timeout_ms: -1,
            escape_body: true,
        }
    }

    pub fn replaces(mut self, id: u32) -> Self {
        self.replaces_id = id;
        self
    }

    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = icon;
        self
    }

    pub fn urgency(mut self, urgency: Urgency) -> Self {
        self.urgency = urgency;
        self
    }

    pub fn action(mut self, key: &'a str, label: &'a str) -> Self {
        self.actions.push((key, label));
        self
    }

    pub fn category(mut self, category: &'a str) -> Self {
        self.category = Some(category);
        self
    }

    pub fn desktop_entry(mut self, entry: &'a str) -> Self {
        self.desktop_entry = Some(entry);
        self
    }

    pub fn timeout_ms(mut self, ms: i32) -> Self {
        self.timeout_ms = ms;
        self
    }

    /// Sends `body` without escaping `&`, `<`, and `>`.
    pub fn raw_body(mut self) -> Self {
        self.escape_body = false;
        self
    }
}

#[cfg(all(target_os = "linux", feature = "notify"))]
mod linux {
    use super::{Notification, Sent, escape_markup};
    use futures_core::Stream;
    use std::borrow::Cow;
    use std::collections::HashMap;
    use std::num::NonZeroUsize;
    use std::pin::Pin;
    use std::sync::{Arc, Condvar, Mutex};
    use std::task::{Poll, Waker};
    use std::time::{Duration, Instant};
    use zbus::{Connection, MatchRule, MessageStream, Variant};

    const NOTIF_IFACE: &str = "org.freedesktop.Notifications";
    const NOTIF_PATH: &str = "/org/freedesktop/Notifications";
    const DBUS_NAME: &str = "org.freedesktop.DBus";
    const DBUS_PATH: &str = "/org/freedesktop/DBus";

    fn connect(bus_address: Option<&str>, timeout: Duration) -> Result<Connection, String> {
        let addr = bus_address
            .map(str::to_owned)
            .or_else(|| std::env::var("DBUS_SESSION_BUS_ADDRESS").ok());
        let builder = match addr.as_deref() {
            Some(a) => zbus::connection::Builder::address(a),
            None => zbus::connection::Builder::session(),
        };
        zbus::block_on(builder.method_timeout(timeout).build()).map_err(|e| e.to_string())
    }

    fn call_notify(conn: &Connection, notif: &Notification<'_>) -> Result<Sent, String> {
        let body: Cow<'_, str> = if notif.escape_body {
            Cow::Owned(escape_markup(notif.body))
        } else {
            Cow::Borrowed(notif.body)
        };
        let mut flat_actions: Vec<&str> = Vec::with_capacity(notif.actions.len() * 2);
        for (k, label) in &notif.actions {
            flat_actions.push(k);
            flat_actions.push(label);
        }
        let mut hints: HashMap<&str, Variant<'_>> = HashMap::new();
        hints.insert("urgency", Variant::U8(notif.urgency.as_u8()));
        if let Some(cat) = notif.category {
            hints.insert("category", Variant::from(cat));
        }
        if let Some(entry) = notif.desktop_entry {
            hints.insert("desktop-entry", Variant::from(entry));
        }
        let reply = zbus::block_on(conn.call_method(
            Some(NOTIF_IFACE),
            NOTIF_PATH,
            Some(NOTIF_IFACE),
            "Notify",
            &(
                notif.app_name,
                notif.replaces_id,
                notif.icon,
                notif.summary,
                body.as_ref(),
                flat_actions,
                hints,
                notif.timeout_ms,
            ),
        ))
        .map_err(|e| e.to_string())?;
        let sender = reply
            .header()
            .sender()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let id = reply.body().deserialize::<u32>().unwrap_or(0);
        Ok(Sent { sender, id })
    }

    /// Returns true if `org.freedesktop.Notifications` is currently owned or
    /// D-Bus activatable on the session bus.
    pub fn is_available() -> bool {
        let Ok(conn) = connect(None, Duration::from_secs(2)) else {
            return false;
        };
        let owned = zbus::block_on(conn.call_method(
            Some(DBUS_NAME),
            DBUS_PATH,
            Some(DBUS_NAME),
            "NameHasOwner",
            &(NOTIF_IFACE,),
        ))
        .ok()
        .and_then(|reply| reply.body().deserialize::<bool>().ok())
        .unwrap_or(false);
        if owned {
            return true;
        }
        zbus::block_on(conn.call_method(
            Some(DBUS_NAME),
            DBUS_PATH,
            Some(DBUS_NAME),
            "ListActivatableNames",
            &(),
        ))
        .ok()
        .and_then(|reply| reply.body().deserialize::<Vec<String>>().ok())
        .is_some_and(|names| names.iter().any(|n| n == NOTIF_IFACE))
    }

    /// Sends a notification over the session bus with a 5-second timeout.
    pub fn send(notif: &Notification<'_>) -> Result<Sent, String> {
        send_with_bus(None, notif, Duration::from_secs(5))
    }

    /// Sends a notification over `bus_address` (or the session bus when `None`).
    pub fn send_with_bus(
        bus_address: Option<&str>,
        notif: &Notification<'_>,
        timeout: Duration,
    ) -> Result<Sent, String> {
        let conn = connect(bus_address, timeout)?;
        call_notify(&conn, notif)
    }

    /// Sends `notif` and waits up to `max_wait` for one of its actions to be
    /// invoked. Subscribes to owner signals and `NameOwnerChanged` before
    /// calling `Notify` so instant clicks, closes, and daemon restarts cannot
    /// race or cross-fire notification IDs.
    pub fn send_and_wait_action(
        notif: &Notification<'_>,
        max_wait: Duration,
    ) -> Result<Option<String>, String> {
        let conn = connect(None, Duration::from_secs(5))?;
        let get_owner = || {
            zbus::block_on(conn.call_method(
                Some(DBUS_NAME),
                DBUS_PATH,
                Some(DBUS_NAME),
                "GetNameOwner",
                &(NOTIF_IFACE,),
            ))
        };
        let owner_reply = match get_owner() {
            Ok(r) => r,
            Err(_) => {
                let _ = zbus::block_on(conn.call_method(
                    Some(DBUS_NAME),
                    DBUS_PATH,
                    Some(DBUS_NAME),
                    "StartServiceByName",
                    &(NOTIF_IFACE, 0u32),
                ));
                get_owner().map_err(|e| e.to_string())?
            }
        };
        let owner = owner_reply
            .body()
            .deserialize::<String>()
            .map_err(|e| e.to_string())?;
        let notif_rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(owner.as_str())
            .interface(NOTIF_IFACE)
            .path(NOTIF_PATH)
            .build()
            .map_err(|e| e.to_string())?;
        let owner_rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(DBUS_NAME)
            .interface(DBUS_NAME)
            .member("NameOwnerChanged")
            .path(DBUS_PATH)
            .arg(0, NOTIF_IFACE)
            .build()
            .map_err(|e| e.to_string())?;
        let mut notif_stream = zbus::block_on(MessageStream::for_match_rule(
            notif_rule,
            &conn,
            NonZeroUsize::new(64),
        ))
        .map_err(|e| e.to_string())?;
        let mut owner_stream = zbus::block_on(MessageStream::for_match_rule(
            owner_rule,
            &conn,
            NonZeroUsize::new(16),
        ))
        .map_err(|e| e.to_string())?;

        let sent = call_notify(&conn, notif)?;
        let notif_id = sent.id;

        struct TimerState {
            expired: bool,
            cancelled: bool,
            waker: Option<Waker>,
        }
        struct TimerGuard(Arc<(Mutex<TimerState>, Condvar)>);
        impl Drop for TimerGuard {
            fn drop(&mut self) {
                let (lock, cv) = &*self.0;
                if let Ok(mut st) = lock.lock() {
                    st.cancelled = true;
                    st.waker = None;
                    cv.notify_all();
                }
            }
        }
        let timer = Arc::new((
            Mutex::new(TimerState {
                expired: false,
                cancelled: false,
                waker: None,
            }),
            Condvar::new(),
        ));
        let _timer_guard = TimerGuard(Arc::clone(&timer));
        let timer_thread = Arc::clone(&timer);
        let _ = std::thread::Builder::new()
            .name("ba-notify-deadline".into())
            .spawn(move || {
                let (lock, cv) = &*timer_thread;
                let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                let deadline = Instant::now() + max_wait;
                while !st.cancelled {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        st.expired = true;
                        if let Some(w) = st.waker.take() {
                            w.wake();
                        }
                        return;
                    }
                    st = cv
                        .wait_timeout(st, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
            });

        enum WaitEvent {
            Notif(Option<zbus::Result<zbus::Message>>),
            Owner(Option<zbus::Result<zbus::Message>>),
            Expired,
        }
        loop {
            let ev = zbus::block_on(std::future::poll_fn(|cx| {
                if let Poll::Ready(item) = Pin::new(&mut notif_stream).poll_next(cx) {
                    return Poll::Ready(WaitEvent::Notif(item));
                }
                if let Poll::Ready(item) = Pin::new(&mut owner_stream).poll_next(cx) {
                    return Poll::Ready(WaitEvent::Owner(item));
                }
                let (lock, _) = &*timer;
                let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                if st.expired {
                    return Poll::Ready(WaitEvent::Expired);
                }
                st.waker = Some(cx.waker().clone());
                Poll::Pending
            }));
            match ev {
                WaitEvent::Expired => return Ok(None),
                WaitEvent::Owner(Some(Ok(msg))) => {
                    if let Ok((name, old_owner, new_owner)) =
                        msg.body().deserialize::<(String, String, String)>()
                        && name == NOTIF_IFACE
                        && old_owner == owner
                        && new_owner != owner
                    {
                        return Ok(None);
                    }
                }
                WaitEvent::Owner(_) => return Ok(None),
                WaitEvent::Notif(Some(Ok(msg))) => {
                    let header = msg.header();
                    let Some(member) = header.member().map(|m| m.as_str()) else {
                        continue;
                    };
                    match member {
                        "ActionInvoked" => {
                            if let Ok((id, key)) = msg.body().deserialize::<(u32, String)>()
                                && id == notif_id
                            {
                                return Ok(Some(key));
                            }
                        }
                        "NotificationClosed" => {
                            if let Ok((id, _reason)) = msg.body().deserialize::<(u32, u32)>()
                                && id == notif_id
                            {
                                return Ok(None);
                            }
                        }
                        _ => {}
                    }
                }
                WaitEvent::Notif(_) => return Ok(None),
            }
        }
    }

    /// Spawns a background thread listening for `ActionInvoked` signals from
    /// `org.freedesktop.Notifications`, invoking `on_action(sender, id, key)`.
    pub fn watch_actions(
        bus_address: Option<&str>,
        on_action: impl Fn(String, u32, String) + Send + 'static,
    ) -> Result<(), String> {
        let addr = bus_address.map(str::to_owned);
        std::thread::Builder::new()
            .name("ba-notify-actions".into())
            .spawn(move || {
                loop {
                    let res: Result<(), String> = (|| {
                        let conn = connect(addr.as_deref(), Duration::from_secs(5))?;
                        let rule = MatchRule::builder()
                            .msg_type(zbus::message::Type::Signal)
                            .interface(NOTIF_IFACE)
                            .member("ActionInvoked")
                            .path(NOTIF_PATH)
                            .build()
                            .map_err(|e| e.to_string())?;
                        let mut stream = zbus::block_on(MessageStream::for_match_rule(
                            rule,
                            &conn,
                            NonZeroUsize::new(64),
                        ))
                        .map_err(|e| e.to_string())?;
                        zbus::block_on(async {
                            while let Some(item) =
                                std::future::poll_fn(|cx| Pin::new(&mut stream).poll_next(cx)).await
                            {
                                let Ok(msg) = item else { continue };
                                let sender = msg
                                    .header()
                                    .sender()
                                    .map(|s| s.to_string())
                                    .unwrap_or_default();
                                if let Ok((id, key)) = msg.body().deserialize::<(u32, String)>() {
                                    on_action(sender, id, key);
                                }
                            }
                        });
                        Ok(())
                    })();
                    if res.is_err() {
                        std::thread::sleep(Duration::from_secs(5));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(all(target_os = "linux", feature = "notify"))]
pub use linux::{is_available, send, send_and_wait_action, send_with_bus, watch_actions};

#[cfg(not(all(target_os = "linux", feature = "notify")))]
pub fn is_available() -> bool {
    false
}

#[cfg(not(all(target_os = "linux", feature = "notify")))]
pub fn send(_notif: &Notification<'_>) -> Result<Sent, String> {
    Err("D-Bus notifications require Linux with the notify feature".into())
}

#[cfg(not(all(target_os = "linux", feature = "notify")))]
pub fn send_with_bus(
    _bus_address: Option<&str>,
    _notif: &Notification<'_>,
    _timeout: std::time::Duration,
) -> Result<Sent, String> {
    Err("D-Bus notifications require Linux with the notify feature".into())
}

#[cfg(not(all(target_os = "linux", feature = "notify")))]
pub fn send_and_wait_action(
    _notif: &Notification<'_>,
    _max_wait: std::time::Duration,
) -> Result<Option<String>, String> {
    Err("D-Bus notifications require Linux with the notify feature".into())
}

#[cfg(not(all(target_os = "linux", feature = "notify")))]
pub fn watch_actions(
    _bus_address: Option<&str>,
    _on_action: impl Fn(String, u32, String) + Send + 'static,
) -> Result<(), String> {
    Err("D-Bus notifications require Linux with the notify feature".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup_and_sets_defaults() {
        assert_eq!(escape_markup("a & b <c>"), "a &amp; b &lt;c&gt;");
        assert_eq!(Urgency::Low.as_u8(), 0);
        assert_eq!(Urgency::Normal.as_u8(), 1);
        assert_eq!(Urgency::Critical.as_u8(), 2);
        let n = Notification::new("App", "Title", "a & b")
            .icon("app-icon")
            .urgency(Urgency::Critical)
            .action("open", "Open")
            .category("device")
            .desktop_entry("app")
            .replaces(7)
            .timeout_ms(3000);
        assert!(n.escape_body);
        assert_eq!(n.replaces_id, 7);
        assert_eq!(n.timeout_ms, 3000);
        assert_eq!(n.actions, vec![("open", "Open")]);
        assert!(!n.raw_body().escape_body);
    }
}
