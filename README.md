<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/Lamproom/brand/main/headers/bar-anchor-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/Lamproom/brand/main/headers/bar-anchor-light.png">
    <img alt="bar-anchor" src="https://raw.githubusercontent.com/Lamproom/brand/main/headers/bar-anchor-dark.png" width="100%">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/Lamproom/bar-anchor/actions/workflows/ci.yml"><img src="https://github.com/Lamproom/bar-anchor/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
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
alike and a fix lands once. With the `gtk` feature:

| Module | What it gives a drawer |
|---|---|
| `drawer` | The layer-shell window with its `Stage`, `Spring` and click-outside watch; `open`/`close`, the toggle rule (`toggle`), timers that run only while open (`every`), telling the daemon it is open (`Presence`, again after a reconnect), `quit`/`exit` that release the mouse binds, screenshots (`shoot`) |
| `motion` | The open motion: the panel unfolds out of the icon from the bar's side, rows slide and fade (`stagger`). Nothing is drawn scaled: GTK rasterizes text afresh at every scale and Pango keeps every scaled font, so a scaled open got slower and bigger each time. A test fails if anything opens scaled |
| `stage` | Places the panel next to the bar and closes on a click around it |
| `look` | The palette as `@ba_` CSS tokens, a base stylesheet for panels, tabs, tiles, rows, badges, hints, footers, menus and scrollbars, the font, and overrides from `~/.config/bar-anchor/style.css` (every drawer) and `~/.config/<app>/style.css` (one) |
| `widgets` | `label`, `wrapped`, `Header`, `Tabs`, `Notice`, `Footer`, `Hold`, `Again`, `Spark`, `meter` |
| `keys` | One keyboard: Esc steps back then closes, Tab/Shift+Tab and 1-9 switch tabs, `/` filters, letters are the app's own but never fire with Ctrl/Alt/Super held or on key repeat |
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

## CI libraries

Ubuntu 24.04 doesn't package gtk4-layer-shell. The `gtk4-layer-shell` action
builds it into `/usr/local`, after dropping apt mirrors that don't resolve
(a dead Azure mirror once made this step take half an hour), and sets
`PKG_CONFIG_PATH` and `LD_LIBRARY_PATH` for the rest of the job.

```yaml
- uses: Lamproom/bar-anchor/.github/actions/gtk4-layer-shell@v0.4.1
  with:
    version: v1.3.0                 # the default; checked against its commit
    packages: libgtk-4-bin          # more apt packages, if any
```

## Releases

`.github/workflows/release.yml` is the release every app shares. An app's own
`release.yml` calls it on a `v*` tag. It checks that the tag is the Cargo
workspace version, builds each target (aarch64 Linux on GitHub's arm runner),
packs `<name>-<target>.tar.gz` (`.zip` on Windows unless
`windows-archive: tar.gz`) with the binaries, README.md, LICENSE and whatever
`include` names, writes `SHA256SUMS` and runs `gh release create
--verify-tag`. Only that last job may write. A run that isn't on a tag builds
the archives and publishes nothing.

```yaml
name: Release
on:
  push:
    tags: ["v*"]
permissions:
  contents: read
jobs:
  release:
    uses: Lamproom/bar-anchor/.github/workflows/release.yml@v0.4.1
    permissions:
      contents: write
    with:
      name: tannoy
      bins: tannoy tannoy-board
      build-args: -p tannoy -p tannoy-board
      include: packaging/completions packaging/man packaging/systemd packaging/examples
      test: true
```

Inputs, besides `name`, `bins` and `build-args`: `title` (the release's name;
`name` capitalized by default), `linux-targets`, `macos-targets`,
`windows-targets`, `macos-bins`/`windows-bins` and
`macos-build-args`/`windows-build-args` when those platforms ship something
else, `include` and `linux-include`, `package-script` (bash run before the
archive is made, with `TARGET`, `OUT` and `DIST` set), `notes-file`
(`docs/releases/{version}.md`; empty generates notes), `test` and
`test-args`, `layer-shell`, `layer-shell-version`, `apt-packages`, `cache`
and `windows-archive`. Outputs: `version` (`1.2.3`) and `tag` (`v1.2.3`).

Tender writes its own notes:

```yaml
    with:
      name: tender
      bins: tender tender-board
      notes-file: docs/releases/{version}.md
      test: true
```

Switchyard ships a tray app on macOS and Windows, then commits its package
manifests in a job of its own, as whoever pushed the tag:

```yaml
jobs:
  release:
    uses: Lamproom/bar-anchor/.github/workflows/release.yml@v0.4.1
    permissions:
      contents: write
    with:
      name: switchyard
      bins: yard yard-board
      build-args: -p yard -p yard-board
      macos-targets: aarch64-apple-darwin x86_64-apple-darwin
      macos-bins: yard yard-tray
      macos-build-args: -p yard -p yard-tray
      windows-targets: x86_64-pc-windows-msvc
      windows-bins: yard yard-tray
      windows-build-args: -p yard -p yard-tray
  manifests:
    needs: release
    runs-on: ubuntu-24.04
    permissions:
      contents: write
    steps:
      - uses: actions/checkout@fbc6f3992d24b796d5a048ff273f7fcc4a7b6c09 # v5.1.0
        with:
          ref: main
      # The archives and SHA256SUMS.
      - uses: actions/download-artifact@d3f86a106a0bac45b974a628896c90dbdf5c8093 # v4.3.0
        with:
          pattern: switchyard-*
          path: artifacts
          merge-multiple: true
      - env:
          VERSION: ${{ needs.release.outputs.version }}
          TAG: ${{ needs.release.outputs.tag }}
        run: |
          # packaging/render.py "$VERSION" ... as before, then:
          git config user.name "$GITHUB_ACTOR"
          git config user.email "$GITHUB_ACTOR_ID+$GITHUB_ACTOR@users.noreply.github.com"
          git add Formula bucket packaging/aur
          git commit -m "chore(release): update package manifests for $TAG" || exit 0
          git push origin main
```

The workflow fetches the `gtk4-layer-shell` action from its own commit, so
the tag in `uses:` pins both.

## The pre-push hook

`tools/pre-push` is the hook every app runs: rustfmt, then clippy for each
platform in `docs/assets/suite.toml` (`checked`, else `platforms`; all three
without the file), the host natively and the rest with `--target`, under
`lowprio` when it's there. `PREPUSH_WINE_TESTS=1` in an app's
`.githooks/env` also runs its Windows tests under wine when wine is installed,
since clippy compiles tests for Windows but never runs them. Apps copy it
verbatim and change it here:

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
