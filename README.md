<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/Lamproom/brand/main/headers/bar-anchor-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/Lamproom/brand/main/headers/bar-anchor-light.png">
    <img alt="bar-anchor" src="https://raw.githubusercontent.com/Lamproom/brand/main/headers/bar-anchor-dark.png" width="100%">
  </picture>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-crate-88c0d0" alt="Rust crate">
  <img src="https://img.shields.io/badge/Wayland-Hyprland%20%C2%B7%20sway%20%C2%B7%20niri-a3be8c" alt="Wayland: Hyprland, sway and niri">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-b48ead" alt="MIT license"></a>
</p>

Open a panel from the waybar icon that was clicked. Waybar doesn't say where
its modules are, so this asks the compositor instead: where the cursor is,
which monitor it's on and which edge the bar sits on. Hyprland knows the
cursor, so the panel opens at the icon; sway and niri know only the monitor,
so the panel opens on that monitor's bar where a `BarHint` from the bar's
config says the icon is. `place` turns the answer into a panel rectangle and
an origin, so the open animation unfolds out of the icon.

It's the shared crate behind the drawers of
[Roundhouse](https://github.com/Lamproom/roundhouse),
[Tannoy](https://github.com/Lamproom/tannoy),
[Logbook](https://github.com/Lamproom/logbook),
[Timetable](https://github.com/Lamproom/timetable),
[Tablet](https://github.com/Lamproom/tablet),
[Waybill](https://github.com/Lamproom/waybill),
[Layover](https://github.com/Lamproom/layover),
[Switchyard](https://github.com/Lamproom/switchyard),
[Tender](https://github.com/Lamproom/tender),
[Daypress](https://github.com/Lamproom/daypress),
[Telegraph](https://github.com/Lamproom/telegraph),
[Coupler](https://github.com/Lamproom/coupler),
[Points](https://github.com/Lamproom/points),
[Lineside](https://github.com/Lamproom/lineside) and
[Concourse](https://github.com/Lamproom/concourse). The first ten each kept
their own copy; by November 2026 there were four versions of it. Building it with the `gtk` feature needs
Rust 1.92.

```toml
[dependencies]
bar-anchor = { git = "https://github.com/Lamproom/bar-anchor", tag = "v0.4.1" }
```

```rust
// The bar's layer-shell namespace (not the drawer's), a hint for sway and
// niri, and whether to center the panel instead of opening it at the icon.
let anchor = bar_anchor::anchor("waybar", bar_anchor::BarHint::default(), false);
// The screen's size, the panel's size and the gap to keep from the bar.
let (rect, origin) = bar_anchor::place(anchor.as_ref(), screen_w, screen_h, 420.0, 360.0, 8.0);
```

## One drawer at a time

`drawers` keeps one drawer open across all the apps. Each drawer process
listens on `$XDG_RUNTIME_DIR/bar-anchor/drawers/<name>.sock`, and a drawer
that opens writes `hide` to every other socket there. It doesn't matter
which app the open drawer belongs to or how the new one opened (a lamp, a
key, the command line), and there is no list of apps to keep up to date.

```rust
// At startup, on the board's main loop side:
let _listener = bar_anchor::drawers::listen("tannoy", move || {
    let _ = tx.send_blocking(Msg::OtherDrawerOpened); // then hide() on the UI thread
})?;
// In show(), when the drawer was closed:
bar_anchor::drawers::opened("tannoy");
```

The message is one line, `hide\n`, so an app in another language can take
part in a few lines (Signal Box does, in Go). A second line, `opened <ns>\n`
with nanoseconds since 1970, is optional: when two drawers open within two
seconds, the one that opened last ignores the other's `hide`, so one of them
stays. A listener holds a lock on `<name>.lock` while it lives, and only
someone who can take that lock removes a socket that refuses connections.

`BAR_ANCHOR_RUNTIME_DIR` moves the folder to `$BAR_ANCHOR_RUNTIME_DIR/drawers`
and gives the mouse binds below another name, so a development build and the
installed drawers leave each other alone.

## A click outside closes it, and still lands

With the `gtk` feature, `outside` closes the drawer on a press anywhere
outside its panel, on any monitor, without taking that press: click Chrome's
address bar with a drawer open and the drawer closes, the address bar has the
click, and the next key you type goes there.

```rust
// bar-anchor = { ..., features = ["gtk"] }; don't set a keyboard mode yourself.
let outside = bar_anchor::outside::Outside::new(&window, "tannoy"); // the layer namespace
outside.connect(move || drawer.hide());
outside.placed(rect);             // each time the panel is placed
outside.opened();                 // first in show()
outside.closing();                // first in hide()
outside.shutdown();               // before every exit: quit(), process::exit
outside.set_bar("my-bar");        // only if the bar's namespace isn't "waybar"
if !outside.swallow_toggle() {}   // before show() on a toggle: see below
```

The window takes pointer input on its panel only. `press` learns of other
presses from Hyprland: while a drawer is open the mouse buttons are bound to
a non-consuming event, and the binds go when it closes. A press on the bar
icon closes the drawer and then runs the bar's command, which would open it
again; `swallow_toggle` says when a toggle is that same press. Needs
Hyprland's Lua config (0.55 or newer). Elsewhere, or when Hyprland stops
reporting, the window keeps the whole monitor, the drawer's own handler closes
it, and that click is spent. The same goes for the drawer's monitor while a
touch screen is attached, since Hyprland doesn't report taps.

`closing` removes the binds on a thread. A process that exits before the
thread is done leaves them in Hyprland, so `shutdown` waits for it, at most
800 ms, whether the drawer is open, closing or closed.

The `Anchor` JSON is the wire format Switchyard started with, so a panel
process can take it on its command line from the bar's process.

## One look, one way to open

Since 0.4.0 the drawers share more than placement, so they look and behave
alike and a fix lands once. The full visual spec, token contract, 5-tier form
taxonomy, and 19-app drift audit live in
[docs/DESIGN-LANGUAGE.md](docs/DESIGN-LANGUAGE.md). With the `gtk` feature:

| Module | What it gives a drawer |
|---|---|
| `drawer` | The layer-shell window with its `Stage`, `Spring` and click-outside watch; `open`/`close`, the toggle rule (`toggle`), timers that run only while open (`every`), telling the daemon it is open (`Presence`, again after a reconnect), `quit`/`exit` that release the mouse binds, screenshots (`shoot`) |
| `motion` | The open motion: the panel unfolds out of the icon from the bar's side, rows slide and fade (`stagger`). Nothing is drawn scaled: GTK rasterizes text afresh at every scale and Pango keeps every scaled font, so a scaled open got slower and bigger each time. A test fails if anything opens scaled |
| `stage` | Places the panel next to the bar and closes on a click around it |
| `look` | The palette as `@ba_` CSS tokens, a base stylesheet for panels, tabs, tiles, rows, badges, hints, footers, menus and scrollbars, the font, and overrides from `~/.config/bar-anchor/style.css` (every drawer) and `~/.config/<app>/style.css` (one) |
| `widgets` | `label`, `wrapped`, `Header`, `Tabs`, `Notice`, `Footer`, `Hold`, `Again`, `Spark`, `meter` |
| `kit` | Shared drawer primitives over `@ba_*` tokens: `WrapBox` / `WrapLayout`, cards, badges, `mark_row_detail`, `kv`, `list_row`, `table_grid`, `scroll_body`, `footer_hints`, confirmation-only `switch_row` / `SwitchHandle`, hybrid Pango-over-Cairo `flow_canvas` / `flow_column` / `flow_node` / `legend_bar`, and font-floor / width-fit / hex audit helpers |
| `keys` | One keyboard: Esc steps back then closes, Tab/Shift+Tab and 1-9 switch tabs, `/` filters, letters are the app's own but never fire with Ctrl/Alt/Super held or on key repeat, and `Press::yields_enter` protects focused entries and activatable controls |
| `boot` | Startup: `--version`, the application, joining the one-drawer group, SIGTERM, the message loop, config watches that follow stowed symlinks |

Without it: `palette` (the colors, held to readable contrast by tests, for
a drawer drawn another way), `link` (a daemon subscription that reconnects
and skips lines it cannot read), `control` (one copy per runtime folder, a
control socket, and handing a second launch's request to the first) and
`setup` (below).

`tools/open-cost` measures what opening a running drawer costs:

```sh
tools/open-cost --process tannoy-board --show 'tannoy show' --hide 'tannoy hide'
```

## Whether the screen is shared

`screencast::watch` calls back when a screen share or recording starts or
stops, on any compositor. With the `screencast` feature (Linux, needs
libpipewire) it follows PipeWire's graph, telling casts from cameras; it also
asks Logbook, whose screen captures PipeWire never sees. When PipeWire goes
away it says so (`pw_connected`, `error`) and reconnects.

```rust
let watch = bar_anchor::screencast::watch(move |u| {
    let _ = tx.send_blocking(Msg::Screen(u.is_active())); // on a worker thread
}); // dropping it stops it
```

## Starting at login

`setup` writes systemd user units (Linux, no GTK), so every app's `setup`
writes the same kind of file. A `Unit` describes one; `render` is the file.

```rust
use bar_anchor::setup::{self, KillMode, Start, Unit};

let daemon = Unit {
    documentation: Some("https://github.com/Lamproom/tannoy".into()),
    kill_mode: Some(KillMode::Process),
    exit_75: true, // another daemon holds the lock: stop, not a failure
    ..Unit::new("tannoy.service", "Tannoy: now playing for waybar",
                setup::command(&exe, &["daemon"]))
};
if setup::user_manager() {
    setup::install(&[daemon], Start::Restart)?; // or No, Enable, Now
}
setup::remove(&["tannoy.service"])?;            // for `setup --uninstall`
```

`Unit::new` starts with the session's defaults: `PartOf=` and `After=`
`graphical-session.target`, `Restart=on-failure`, `RestartSec=2` and
`WantedBy=graphical-session.target`. The fields cover `Wants=`,
`Requisite=graphical-session.target`, `Restart=always`, `KillMode=`,
`TimeoutStopSec=` and a comment above each group. `unit_dir()` honors
`XDG_CONFIG_HOME`. `install` fails when `daemon-reload` or `enable` does, but
not when a unit won't start (a drawer outside a graphical session can't);
systemctl says why.

## Local releases

All Lamproom Rust apps build and publish releases locally from a Linux workstation instead of running GitHub Actions CI or release workflows. Prebuilt archives ship for `x86_64-unknown-linux-gnu` (built in Ubuntu 24.04 Docker for glibc 2.39 compatibility), optional static `x86_64-unknown-linux-musl`, and optional `x86_64-pc-windows-msvc` (cross-compiled via `cargo-xwin`). macOS and `aarch64` Linux users compile from source.

- `tools/yard.Dockerfile` is the shared builder (Ubuntu 24.04): GTK 4, `gtk4-layer-shell` v1.3.0 (pinned commit `1c963c51514581c41b9bdae08cdf69171265cdda`), PipeWire, libclang, potrace, Taskwarrior 3.6.0 (built from its pinned source, for waybill's tests), Vulkan drivers, mingw-w64, musl, wine, and Rust 1.101.0 with clippy, rustfmt, the Windows, macOS and musl targets, `cargo-deny` and `cargo-xwin`. Each app copies it verbatim to `docker/yard.Dockerfile`, which its `.yard.toml` `[remote]` table names, so its heavy jobs run in it on a Switchyard place (hoarfrost), here only when the place is full or down.
- `tools/release.sh` reads `release.toml` at an app's repo root, validates tags and optional `extra_version_checks`, runs `fmt`/`clippy`/`test`/`cargo deny` on a clean detached worktree, builds and smoke-tests the release archives, writes `SHA256SUMS`, pushes the tag and runs `gh release create`, executes any `post_release` command, updates `Lamproom/pkgbuilds`, and installs the new package locally. The checks and the build steps (`tools/release-build.sh`) go through `lowprio`, so they run on the app's place and bring their archives back through `[remote].outputs` (`.yard-out`); any build step that lands here runs in the same image under Docker. Publishing, the pkgbuild and the install stay on this workstation.

```sh
~/Sites/bar-anchor/tools/release.sh [--dry-run] [--skip-tests] [--no-pkgbuild] [--no-install] [vX.Y.Z]
```

An app opts in to the place with:

```sh
mkdir -p docker && cp ../bar-anchor/tools/yard.Dockerfile docker/yard.Dockerfile
cp ../bar-anchor/.yard.toml .yard.toml   # then keep only its [remote] table
printf '/.yard-cargo\n/.yard-out\n' >> .gitignore
```

## The pre-push hook

`tools/pre-push` is the hook every app runs verbatim as `.githooks/pre-push`. Since there is no GitHub Actions CI, it is the gate before every push:

- On `v*` tag pushes, checks `Cargo.toml` and any `release.toml` `extra_version_checks` against the tagged commit.
- Skips build and test steps on docs/artwork-only pushes.
- Runs `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` for each claimed platform (`PREPUSH_PLATFORMS` in `.githooks/env`, else `checked`/`platforms` in `docs/assets/suite.toml`, else all three), `cargo test --workspace --locked` on the host, optional Windows tests under `wine` (`PREPUSH_WINE_TESTS=1`), and `cargo deny check bans licenses sources` when `deny.toml` and `cargo-deny` are present.
- Everything after rustfmt is one job, `.githooks/pre-push --checks`, handed to `lowprio`: a `yard exec` that runs on the app's Switchyard place when its `.yard.toml` has `[remote]`, so a push does not wait on this desktop's main line.

```sh
cp ../bar-anchor/tools/pre-push .githooks/pre-push
git config core.hooksPath .githooks
```

## Changing it

A change lands here, gets a new tag (`v0.1.1`, or `v0.2.0` when an app has
to change with it), and each app moves its `tag` when it wants the change.
The checks in [AGENTS.md](AGENTS.md) all pass before a tag.

## License

MIT
