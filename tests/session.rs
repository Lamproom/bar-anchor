//! The parts that go by the environment, against fake compositors. One test,
//! since the environment belongs to the whole process.
#![cfg(target_os = "linux")]

use bar_anchor::{BarHint, Edge};
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);

fn set(key: &str, value: impl AsRef<std::ffi::OsStr>) {
    // SAFETY: nothing else in this process reads the environment meanwhile.
    unsafe { std::env::set_var(key, value) }
}

fn unset(key: &str) {
    // SAFETY: as above.
    unsafe { std::env::remove_var(key) }
}

fn hyprland(dir: &Path, log: Arc<Mutex<Vec<String>>>) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("hyprland.lock"), "1\nwayland-1\n").unwrap();
    let events = UnixListener::bind(dir.join(".socket2.sock")).unwrap();
    std::thread::spawn(move || {
        let mut held = vec![];
        for s in events.incoming() {
            held.push(s);
        }
    });
    let l = UnixListener::bind(dir.join(".socket.sock")).unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let cmd = String::from_utf8_lossy(&buf[..n]).into_owned();
            let reply = match cmd.as_str() {
                "j/cursorpos" => r#"{"x":100,"y":5}"#,
                "j/monitors" => {
                    r#"[{"name":"DP-1","x":0,"y":0,"width":1000,"height":800,"reserved":[0,30,0,0],"activeWorkspace":{"id":1,"name":"1"}},
                        {"name":"DP-2","x":1000,"y":0,"width":1000,"height":800,"focused":true,"activeWorkspace":{"id":2,"name":"2"}}]"#
                }
                "j/workspaces" => include_str!("../fixtures/hypr-workspaces.json"),
                "j/activeworkspace" => {
                    r#"{"id":2,"name":"2","monitor":"DP-2","windows":1,"hasfullscreen":false,"lastwindowtitle":"shell","tiledLayout":"scrolling"}"#
                }
                "j/clients" => include_str!("../fixtures/hypr-clients.json"),
                "j/activewindow" => {
                    r#"{"address":"0xaaa","mapped":true,"hidden":false,"visible":true,"at":[10,10],"size":[1260,1380],"workspace":{"id":4,"name":"4"},"monitor":1,"class":"kitty","initialClass":"kitty","title":"shell","pid":100,"focusHistoryID":0}"#
                }
                "j/binds" => include_str!("../fixtures/hypr-binds.json"),
                "j/locked" => r#"{"locked":true}"#,
                "j/getoption misc:focus_on_activate" => {
                    r#"{"option":"misc:focus_on_activate","bool":false,"set":true}"#
                }
                "j/layers" => {
                    r#"{"DP-1":{"levels":{"2":[{"x":0,"y":0,"w":1000,"h":30,"namespace":"waybar"}]}}}"#
                }
                c if c.starts_with("dispatch hl.dsp.window.close(") => "unknown dispatcher",
                _ => "ok",
            };
            log.lock().unwrap().push(cmd);
            let _ = s.write_all(reply.as_bytes());
        }
    });
}

fn sway(path: &Path, log: Arc<Mutex<Vec<String>>>) {
    let l = UnixListener::bind(path).unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut head = [0; 14];
            if s.read_exact(&mut head).is_err() {
                continue;
            }
            let len = u32::from_ne_bytes([head[6], head[7], head[8], head[9]]) as usize;
            let mut payload = vec![0u8; len];
            if len > 0 && s.read_exact(&mut payload).is_err() {
                continue;
            }
            let kind = u32::from_ne_bytes([head[10], head[11], head[12], head[13]]);
            let body: Vec<u8> = match kind {
                0 => {
                    let cmd = String::from_utf8_lossy(&payload).into_owned();
                    let fail = cmd.contains("fail");
                    log.lock().unwrap().push(cmd);
                    if fail {
                        br#"[{"success":false,"error":"no match"}]"#.to_vec()
                    } else {
                        br#"[{"success":true}]"#.to_vec()
                    }
                }
                1 => include_bytes!("../fixtures/sway-workspaces.json").to_vec(),
                3 => include_bytes!("../fixtures/sway-outputs.json").to_vec(),
                4 => include_bytes!("../fixtures/sway-tree.json").to_vec(),
                _ => b"[]".to_vec(),
            };
            let mut out = b"i3-ipc".to_vec();
            out.extend((body.len() as u32).to_ne_bytes());
            out.extend(&head[10..]);
            out.extend(body);
            let _ = s.write_all(&out);
        }
    });
}

fn niri(path: &Path, log: Arc<Mutex<Vec<String>>>, casts_reply: &'static str) {
    let l = UnixListener::bind(path).unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            if n == 0 {
                continue;
            }
            let line = String::from_utf8_lossy(&buf[..n]).trim().to_owned();
            log.lock().unwrap().push(line.clone());
            let raw = match line.as_str() {
                "\"FocusedOutput\"" => include_str!("../fixtures/niri-focused-output.json"),
                "\"Outputs\"" => include_str!("../fixtures/niri-outputs.json"),
                "\"Workspaces\"" => include_str!("../fixtures/niri-workspaces.json"),
                "\"Windows\"" => include_str!("../fixtures/niri-windows.json"),
                "\"FocusedWindow\"" => {
                    r#"{"Ok":{"FocusedWindow":{"id":42,"title":"main.rs","app_id":"kitty","pid":300,"workspace_id":10,"is_focused":true,"is_floating":false,"is_urgent":false}}}"#
                }
                "\"Casts\"" => casts_reply,
                l if l.contains("\"FocusWorkspace\"") && l.contains("99") => {
                    r#"{"Err":"no such workspace"}"#
                }
                _ => r#"{"Ok":"Handled"}"#,
            };
            let compact = serde_json::from_str::<serde_json::Value>(raw)
                .map(|v| serde_json::to_string(&v).unwrap())
                .unwrap_or_else(|_| raw.to_owned());
            let _ = s.write_all(compact.as_bytes());
            let _ = s.write_all(b"\n");
        }
    });
}

#[test]
fn finds_its_way_by_the_environment() {
    let dir = std::env::temp_dir().join(format!("ba-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for k in [
        "SWAYSOCK",
        "NIRI_SOCKET",
        "ROADBED_SOCKET",
        "ROADBED_CONFIG",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "BAR_ANCHOR_RUNTIME_DIR",
    ] {
        unset(k);
    }
    set("WAYLAND_DISPLAY", "wayland-1");
    set("XDG_RUNTIME_DIR", &dir);
    let monitor =
        |center| bar_anchor::anchor("waybar", BarHint::default(), center).and_then(|a| a.monitor);

    // Nothing to ask.
    assert_eq!(bar_anchor::compositor(), None);
    assert_eq!(monitor(false), None);

    // Hyprland.
    let log = Arc::new(Mutex::new(vec![]));
    hyprland(&dir.join("hypr/live"), log.clone());
    set("HYPRLAND_INSTANCE_SIGNATURE", "live");
    assert_eq!(bar_anchor::compositor(), Some("Hyprland"));
    let a = bar_anchor::anchor("waybar", BarHint::default(), false).unwrap();
    assert_eq!((a.monitor.as_deref(), a.edge), (Some("DP-1"), Edge::Top));
    assert_eq!((a.x, a.y), (100.0, 5.0));
    // Centered, it is the focused monitor that counts, not the cursor's.
    assert_eq!(monitor(true).as_deref(), Some("DP-2"));

    // sway started inside it.
    let sock = dir.join("sway.sock");
    let sway_log = Arc::new(Mutex::new(vec![]));
    sway(&sock, sway_log.clone());
    set("SWAYSOCK", &sock);
    assert_eq!(bar_anchor::compositor(), Some("Hyprland"));
    set("WAYLAND_DISPLAY", "wayland-2");
    assert_eq!(bar_anchor::compositor(), Some("sway"));
    assert_eq!(monitor(false).as_deref(), Some("WL-2"));
    assert!(bar_anchor::press::watch("drawer", |_| {}).is_none());

    // Typed sway queries, actions, and explicit Unsupported responses.
    assert_eq!(
        bar_anchor::compositor_kind(),
        Some(bar_anchor::Compositor::Sway)
    );
    assert_eq!(bar_anchor::niri_like_socket(), None);
    assert_eq!(bar_anchor::monitors().unwrap().len(), 2);
    assert_eq!(bar_anchor::workspaces().unwrap().len(), 2);
    assert_eq!(bar_anchor::active_workspace().unwrap().unwrap().id, 1);
    assert_eq!(bar_anchor::windows().unwrap().len(), 4);
    assert_eq!(
        bar_anchor::active_window().unwrap().unwrap().app_id,
        "kitty"
    );
    bar_anchor::switch_workspace(&bar_anchor::WorkspaceRef::Id(2)).unwrap();
    bar_anchor::focus(&bar_anchor::WindowTarget::Id("10".into())).unwrap();
    bar_anchor::close(&bar_anchor::WindowTarget::Id("11".into())).unwrap();
    bar_anchor::move_window(
        &bar_anchor::WindowTarget::Id("12".into()),
        &bar_anchor::WorkspaceRef::Name("work".into()),
        true,
    )
    .unwrap();
    assert!(bar_anchor::binds().unwrap_err().is_unsupported());
    assert!(bar_anchor::session_locked().unwrap_err().is_unsupported());
    assert!(
        bar_anchor::honors_activation()
            .unwrap_err()
            .is_unsupported()
    );
    assert!(
        bar_anchor::dispatch_bind("hl.dsp.exit()")
            .unwrap_err()
            .is_unsupported()
    );
    assert!(matches!(
        bar_anchor::screencasting().unwrap(),
        bar_anchor::ScreencastStatus::Unsupported {
            compositor: bar_anchor::Compositor::Sway,
            ..
        }
    ));
    assert!(bar_anchor::switch_workspace(&bar_anchor::WorkspaceRef::Name("fail".into())).is_err());
    {
        let cmds = sway_log.lock().unwrap();
        assert!(cmds.iter().any(|c| c == "workspace number 2"));
        assert!(cmds.iter().any(|c| c == "[con_id=10] focus"));
        assert!(cmds.iter().any(|c| c == "[con_id=11] kill"));
        assert!(
            cmds.iter()
                .any(|c| c == "[con_id=12] move container to workspace \"work\"; [con_id=12] focus")
        );
    }

    // It answers but won't say: the outer session's monitors are no help.
    let mute = dir.join("mute.sock");
    let l = UnixListener::bind(&mute).unwrap();
    std::thread::spawn(move || l.incoming().for_each(drop));
    set("SWAYSOCK", &mute);
    assert_eq!(monitor(false), None);
    set("SWAYSOCK", &sock);

    // sway, and what a Hyprland that crashed left behind.
    let dead = dir.join("hypr/dead");
    std::fs::create_dir_all(&dead).unwrap();
    drop(UnixListener::bind(dead.join(".socket.sock")).unwrap());
    set("HYPRLAND_INSTANCE_SIGNATURE", "dead");
    set("WAYLAND_DISPLAY", "wayland-1");
    assert_eq!(bar_anchor::compositor(), Some("sway"));
    assert_eq!(monitor(false).as_deref(), Some("WL-2"));

    // Drawers go by the runtime folder, or the development one.
    unset("SWAYSOCK");
    set("HYPRLAND_INSTANCE_SIGNATURE", "live");
    // Typed Hyprland queries, legacy fallback, injection guard, and status checks.
    assert_eq!(
        bar_anchor::compositor_kind(),
        Some(bar_anchor::Compositor::Hyprland)
    );
    assert_eq!(bar_anchor::niri_like_socket(), None);
    assert_eq!(bar_anchor::monitors().unwrap().len(), 2);
    assert_eq!(bar_anchor::workspaces().unwrap().len(), 2);
    assert_eq!(bar_anchor::active_workspace().unwrap().unwrap().id, 2);
    assert_eq!(bar_anchor::windows().unwrap().len(), 2);
    assert_eq!(
        bar_anchor::active_window().unwrap().unwrap().app_id,
        "kitty"
    );
    assert_eq!(bar_anchor::binds().unwrap().len(), 2);
    assert!(bar_anchor::session_locked().unwrap());
    assert!(!bar_anchor::honors_activation().unwrap());
    assert!(matches!(
        bar_anchor::screencasting().unwrap(),
        bar_anchor::ScreencastStatus::EventStreamOnly {
            compositor: bar_anchor::Compositor::Hyprland
        }
    ));
    bar_anchor::focus(&bar_anchor::WindowTarget::AppId("kitty".into())).unwrap();
    bar_anchor::close(&bar_anchor::WindowTarget::Id("0xbbb".into())).unwrap();
    bar_anchor::move_window(
        &bar_anchor::WindowTarget::Id("0xaaa".into()),
        &bar_anchor::WorkspaceRef::Id(3),
        true,
    )
    .unwrap();
    bar_anchor::switch_workspace(&bar_anchor::WorkspaceRef::Id(4)).unwrap();
    assert!(bar_anchor::focus(&bar_anchor::WindowTarget::Id("0x1;bad".into())).is_err());
    {
        let cmds = log.lock().unwrap();
        assert!(
            cmds.iter()
                .any(|c| c == "dispatch hl.dsp.focus({ window = \"address:0xaaa\" })")
        );
        // Legacy fallback ran after the fake rejected hl.dsp.window.close.
        assert!(
            cmds.iter()
                .any(|c| c == "dispatch closewindow address:0xbbb")
        );
        assert!(cmds.iter().any(|c| {
            c == "dispatch hl.dsp.window.move({ window = \"address:0xaaa\", workspace = 3, follow = true })"
        }));
        assert!(
            cmds.iter()
                .any(|c| c == "dispatch hl.dsp.focus({ workspace = 4 })")
        );
    }

    // Daemon-resilient discovery when HYPRLAND_INSTANCE_SIGNATURE is stale or unset.
    set("HYPRLAND_INSTANCE_SIGNATURE", "dead");
    assert_eq!(
        bar_anchor::hypr::socket().as_deref(),
        Some(dir.join("hypr/live/.socket.sock").as_path())
    );
    assert_eq!(
        bar_anchor::hypr::event_socket().as_deref(),
        Some(dir.join("hypr/live/.socket2.sock").as_path())
    );
    assert_eq!(bar_anchor::compositor(), Some("Hyprland"));
    unset("HYPRLAND_INSTANCE_SIGNATURE");
    assert_eq!(bar_anchor::compositor(), Some("Hyprland"));
    assert_eq!(bar_anchor::monitors().unwrap().len(), 2);
    set("HYPRLAND_INSTANCE_SIGNATURE", "live");

    // niri typed queries, actions, Casts, and explicit Unsupported responses.
    let niri_sock = dir.join("niri.wayland-1.4242.sock");
    let niri_log = Arc::new(Mutex::new(vec![]));
    niri(
        &niri_sock,
        niri_log.clone(),
        include_str!("../fixtures/niri-casts.json"),
    );
    set("NIRI_SOCKET", &niri_sock);
    unset("HYPRLAND_INSTANCE_SIGNATURE");
    assert_eq!(bar_anchor::compositor(), Some("niri"));
    assert_eq!(
        bar_anchor::niri_like_socket().as_deref(),
        Some(niri_sock.as_path())
    );
    assert_eq!(bar_anchor::monitors().unwrap().len(), 1);
    assert_eq!(bar_anchor::workspaces().unwrap().len(), 2);
    assert_eq!(bar_anchor::active_workspace().unwrap().unwrap().id, 1);
    assert_eq!(bar_anchor::windows().unwrap().len(), 2);
    assert_eq!(
        bar_anchor::active_window().unwrap().unwrap().app_id,
        "kitty"
    );
    assert_eq!(
        bar_anchor::screencasting().unwrap(),
        bar_anchor::ScreencastStatus::Active { count: 1 }
    );
    bar_anchor::focus(&bar_anchor::WindowTarget::Id("42".into())).unwrap();
    bar_anchor::close(&bar_anchor::WindowTarget::Id("43".into())).unwrap();
    bar_anchor::move_window(
        &bar_anchor::WindowTarget::Id("42".into()),
        &bar_anchor::WorkspaceRef::Id(2),
        false,
    )
    .unwrap();
    bar_anchor::switch_workspace(&bar_anchor::WorkspaceRef::Id(1)).unwrap();
    assert!(bar_anchor::switch_workspace(&bar_anchor::WorkspaceRef::Id(99)).is_err());
    // niri reports no binds over its socket: they come from its config.
    let niri_config = dir.join("niri.kdl");
    std::fs::write(
        &niri_config,
        "binds {\n    Mod+Space { spawn \"concourse\" \"toggle\"; }\n}\n",
    )
    .unwrap();
    set("NIRI_CONFIG", &niri_config);
    let binds = bar_anchor::binds().unwrap();
    assert_eq!(binds.len(), 1);
    assert_eq!(
        binds[0].argv.as_deref().unwrap(),
        ["concourse".to_string(), "toggle".to_string()]
    );
    unset("NIRI_CONFIG");
    assert!(bar_anchor::session_locked().unwrap_err().is_unsupported());
    assert!(
        bar_anchor::honors_activation()
            .unwrap_err()
            .is_unsupported()
    );
    assert!(
        bar_anchor::dispatch_bind("hl.dsp.exit()")
            .unwrap_err()
            .is_unsupported()
    );
    {
        let reqs = niri_log.lock().unwrap();
        assert!(
            reqs.iter()
                .any(|r| r.contains("\"FocusWindow\":{\"id\":42}"))
        );
        assert!(
            reqs.iter()
                .any(|r| r.contains("\"CloseWindow\":{\"id\":43}"))
        );
        assert!(reqs.iter().any(|r| {
            r.contains("\"MoveWindowToWorkspace\"")
                && r.contains("\"window_id\":42")
                && r.contains("\"focus\":false")
        }));
        assert!(
            reqs.iter()
                .any(|r| r.contains("\"FocusWorkspace\":{\"reference\":{\"Index\":1}}"))
        );
    }

    // niri dual-output G9 layout: numeric workspace names map to global ids and
    // dispatch by Name instead of per-output Index.
    let g9_sock = dir.join("niri.wayland-1.4243.sock");
    let g9_log = Arc::new(Mutex::new(vec![]));
    {
        let l = UnixListener::bind(&g9_sock).unwrap();
        let g9_log = g9_log.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut buf = [0; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let line = String::from_utf8_lossy(&buf[..n]).trim().to_owned();
                g9_log.lock().unwrap().push(line.clone());
                let raw = match line.as_str() {
                    "\"Workspaces\"" => {
                        r#"{"Ok":{"Workspaces":[
                            {"id":1,"idx":1,"name":"1","output":"DP-3","is_active":false,"is_focused":false,"is_urgent":false},
                            {"id":4,"idx":2,"name":"6","output":"DP-3","is_active":true,"is_focused":true,"is_urgent":false},
                            {"id":5,"idx":1,"name":"2","output":"DP-2","is_active":true,"is_focused":false,"is_urgent":false},
                            {"id":11,"idx":3,"name":null,"output":"DP-3","is_active":false,"is_focused":false,"is_urgent":false},
                            {"id":12,"idx":2,"name":null,"output":"DP-2","is_active":false,"is_focused":false,"is_urgent":false}
                        ]}}"#
                    }
                    "\"Windows\"" => {
                        r#"{"Ok":{"Windows":[{"id":77,"title":"Waybill","app_id":"io.github.nathanielinman.Waybill","pid":500,"workspace_id":4,"is_focused":true,"is_floating":false,"is_urgent":false}]}}"#
                    }
                    "\"FocusedWindow\"" => {
                        r#"{"Ok":{"FocusedWindow":{"id":77,"title":"Waybill","app_id":"io.github.nathanielinman.Waybill","pid":500,"workspace_id":4,"is_focused":true,"is_floating":false,"is_urgent":false}}}"#
                    }
                    "\"Outputs\"" => {
                        r#"{"Ok":{"Outputs":{
                            "DP-3":{"name":"DP-3","logical":{"x":0,"y":0,"width":2560,"height":1440,"scale":1.0}},
                            "DP-2":{"name":"DP-2","logical":{"x":2560,"y":0,"width":2560,"height":1440,"scale":1.0}}
                        }}}"#
                    }
                    _ => r#"{"Ok":"Handled"}"#,
                };
                let compact = serde_json::from_str::<serde_json::Value>(raw)
                    .map(|v| serde_json::to_string(&v).unwrap())
                    .unwrap();
                let _ = s.write_all(compact.as_bytes());
                let _ = s.write_all(b"\n");
            }
        });
    }
    set("NIRI_SOCKET", &g9_sock);
    unset("HYPRLAND_INSTANCE_SIGNATURE");
    assert_eq!(bar_anchor::active_workspace().unwrap().unwrap().id, 6);
    assert_eq!(
        bar_anchor::active_window().unwrap().unwrap().workspace_id,
        6
    );
    let g9_ws: Vec<i64> = bar_anchor::workspaces()
        .unwrap()
        .into_iter()
        .map(|w| w.id)
        .collect();
    assert_eq!(g9_ws, vec![1, 2, 3, 6, 7]);
    bar_anchor::switch_workspace(&bar_anchor::WorkspaceRef::Id(6)).unwrap();
    bar_anchor::move_window(
        &bar_anchor::WindowTarget::Id("77".into()),
        &bar_anchor::WorkspaceRef::Id(2),
        true,
    )
    .unwrap();
    bar_anchor::switch_workspace(&bar_anchor::WorkspaceRef::Id(7)).unwrap();
    {
        let reqs = g9_log.lock().unwrap();
        assert!(
            reqs.iter()
                .any(|r| r.contains("\"FocusWorkspace\":{\"reference\":{\"Name\":\"6\"}}"))
        );
        assert!(reqs.iter().any(|r| {
            r.contains("\"MoveWindowToWorkspace\"")
                && r.contains("\"window_id\":77")
                && r.contains("\"reference\":{\"Name\":\"2\"}")
                && r.contains("\"focus\":true")
        }));
        assert!(
            reqs.iter()
                .any(|r| r.contains("\"FocusWorkspace\":{\"reference\":{\"Id\":12}}"))
        );
    }
    unset("NIRI_SOCKET");

    // Roadbed v0.2.0: exact cursor+layer anchoring, window rects, lock/activation,
    // niri_like_socket, and EventStream pointer press watching.
    let rb_sock = dir.join("roadbed.wayland-1.5151.sock");
    {
        let l = UnixListener::bind(&rb_sock).unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut buf = [0; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let line = String::from_utf8_lossy(&buf[..n]).trim().to_owned();
                if line == "\"EventStream\"" {
                    std::thread::spawn(move || {
                        let _ = s.write_all(
                            b"{\"Ok\":\"Handled\"}\n{\"RoadbedPointerPress\":{\"x\":3100.0,\"y\":1418.0,\"button\":272}}\n",
                        );
                        let mut hold = [0u8; 1];
                        let _ = s.read(&mut hold);
                    });
                    continue;
                }
                let raw = match line.as_str() {
                    "\"RoadbedInfo\"" => {
                        r#"{"Ok":{"RoadbedInfo":{"version":"0.2.0","base_niri":"26.12","shell_socket":null,"siding_workspace":"siding","active_profile":"desk","active_drawer":null,"trust_active":false,"blocked_focus_steals":1,"locked":true,"honors_activation":false,"cursor_x":3100.0,"cursor_y":1418.0}}}"#
                    }
                    "\"RoadbedLayers\"" => {
                        r#"{"Ok":{"RoadbedLayers":[{"namespace":"gantry","output":"DP-2","layer":"top","x":2560.0,"y":1400.0,"width":2560.0,"height":40.0,"pid":10}]}}"#
                    }
                    "\"Outputs\"" => {
                        r#"{"Ok":{"Outputs":{"DP-3":{"name":"DP-3","logical":{"x":0,"y":0,"width":2560,"height":1440,"scale":1.0}},"DP-2":{"name":"DP-2","logical":{"x":2560,"y":0,"width":2560,"height":1440,"scale":1.0}}}}}"#
                    }
                    "\"Workspaces\"" => {
                        r#"{"Ok":{"Workspaces":[{"id":10,"idx":1,"name":"code","output":"DP-2","is_active":true,"is_focused":true,"is_urgent":false}]}}"#
                    }
                    "\"Windows\"" => {
                        r#"{"Ok":{"Windows":[{"id":43,"title":"Chat","app_id":"Slack","pid":301,"workspace_id":10,"is_focused":false,"is_floating":true,"is_urgent":false}]}}"#
                    }
                    "\"RoadbedWindowRects\"" => {
                        r#"{"Ok":{"RoadbedWindowRects":[{"window_id":43,"app_id":"Slack","title":"Chat","output":"DP-2","x":2800.0,"y":120.0,"width":900.0,"height":700.0,"floating":true,"redaction":"none"}]}}"#
                    }
                    _ => r#"{"Ok":"Handled"}"#,
                };
                let _ = s.write_all(raw.as_bytes());
                let _ = s.write_all(b"\n");
            }
        });
    }
    set("ROADBED_SOCKET", &rb_sock);
    assert_eq!(bar_anchor::compositor(), Some("roadbed"));
    assert_eq!(
        bar_anchor::compositor_kind(),
        Some(bar_anchor::Compositor::Roadbed)
    );
    assert_eq!(
        bar_anchor::niri_like_socket().as_deref(),
        Some(rb_sock.as_path())
    );
    let rb_anchor = bar_anchor::anchor("waybar", BarHint::default(), false).unwrap();
    assert_eq!(rb_anchor.monitor.as_deref(), Some("DP-2"));
    assert_eq!(rb_anchor.edge, Edge::Bottom);
    assert_eq!((rb_anchor.x, rb_anchor.y), (540.0, 1418.0));
    assert_eq!(rb_anchor.reserved, [0.0, 0.0, 0.0, 40.0]);
    let rb_wins = bar_anchor::windows().unwrap();
    assert_eq!(rb_wins.len(), 1);
    assert!(rb_wins[0].has_geometry);
    assert_eq!(
        (
            rb_wins[0].x,
            rb_wins[0].y,
            rb_wins[0].width,
            rb_wins[0].height
        ),
        (2800.0, 120.0, 900.0, 700.0)
    );
    assert!(bar_anchor::session_locked().unwrap());
    assert!(!bar_anchor::honors_activation().unwrap());
    let (ptx, prx) = mpsc::channel();
    let rb_presses = bar_anchor::press::watch("drawer", move |p| {
        let _ = ptx.send(p);
    })
    .unwrap();
    assert_eq!(
        prx.recv_timeout(WAIT),
        Ok(bar_anchor::press::Press {
            x: 3100.0,
            y: 1418.0
        })
    );
    rb_presses.close();
    unset("ROADBED_SOCKET");

    set("HYPRLAND_INSTANCE_SIGNATURE", "live");

    let usual = dir.join("bar-anchor/drawers");
    assert_eq!(bar_anchor::drawers::dir(), Some(usual.clone()));
    set("BAR_ANCHOR_RUNTIME_DIR", "");
    assert_eq!(bar_anchor::drawers::dir(), Some(usual));
    let bound = |log: &Arc<Mutex<Vec<String>>>| {
        let l = log.lock().unwrap();
        l.iter().rfind(|c| c.contains("hl.bind")).unwrap().clone()
    };
    bar_anchor::press::watch("drawer", |_| {}).unwrap().close();
    assert!(bound(&log).contains("__bar_anchor_drawer\""));
    let dev = dir.join("dev");
    set("BAR_ANCHOR_RUNTIME_DIR", &dev);
    assert_eq!(bar_anchor::drawers::dir(), Some(dev.join("drawers")));
    bar_anchor::press::watch("drawer", |_| {}).unwrap().close();
    assert!(bound(&log).contains("__bar_anchor_drawer-"));
    assert!(log.lock().unwrap().last().unwrap().contains(".id=="));

    let (tx, rx) = mpsc::channel();
    let _l = bar_anchor::drawers::listen("one", move || tx.send(()).unwrap()).unwrap();
    assert!(dev.join("drawers/one.sock").exists());
    bar_anchor::drawers::opened("two");
    rx.recv_timeout(WAIT).unwrap();
    bar_anchor::drawers::opened("one");
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
