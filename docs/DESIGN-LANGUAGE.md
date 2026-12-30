# Lamproom UI design language

This document is the UI specification for the Lamproom suite: the 18 bar lamps, `Gantry` (`LR-19`), `Depot` (`LR-20`), ephemeral overlays and portal dialogs, and standalone desktop windows (`Freight`, `Waybill`, `Switchyard`, `Lineside`).

`Lamproom/brand` (`BRAND.md`) owns marks, lockups, banners, and marketing fonts. This file in `bar-anchor` (`LR-12`) owns everything rendered at runtime inside GTK4 layer-shell drawers, Cairo instruments, WebKitGTK (`Signal Box`), and desktop windows.

## 1. Purpose and how to audit against this spec

Every app pins `bar-anchor` by git tag, yet UI rules evolved independently across 19 repositories. Compare any app against this spec when reviewing a UI PR, upgrading a `bar-anchor` tag, or auditing drift:

1. Check the app's pinned `bar-anchor` tag against the latest release (`v0.15.0` as of 2026-12-30).
2. Run the static checks: zero hardcoded hex colors (`bar_anchor::kit::has_hex_color`), only defined `@ba_*` tokens, zero `@ba_ink` used as a background fill, and `em` font sizing with no rules below `0.81em` (`10.4px` at `1.0x`).
3. Run the runtime checks on a display: `kit::assert_width_fit` at default and large scale, `kit::assert_font_floor` at `DEFAULT_FONT_FLOOR_PX * scale.factor()`, and visual inspection in both `Nord` (dark) and `Paper` (light).
4. Walk the 15-point checklist in section 9 and record deviations in section 8.

Sections 2 through 7 lock the v2.0 Direction A contracts implemented in `bar-anchor v0.15.0`. Section 8 records the 2026-12-30 drift audit across all 19 apps. Section 10 records the locked v2.0 decision and phased rollout status.

## 2. Design philosophy and non-negotiable principles

### Honest lamps
- Stay quiet when healthy. Healthy secondary items stay neutral; trouble cards rise to the top and take stronger borders and tints.
- Red stays red until a human acts (or the underlying fault actually clears).
- Report unverified state plainly (for example, `Tablet` uses plain foreground text for a tunnel that is up before a probe answers through it).

### Confirmation-only truth
- Controls never lie optimistically. Switches use `bar_anchor::kit::switch_row` and `SwitchHandle::sync`: the visual knob stays at the last confirmed daemon state until a snapshot confirms the change.
- Guarded actions use one of three shared patterns:
  - Hold to confirm: `widgets::Hold` (`1200ms`, `progressbar.hold`).
  - Press twice within a window: `widgets::Again` (`4s`).
  - Press-again button confirm: arms for `3s` with `Confirm?` styling before executing (`bar_anchor::kit::confirm_button`).
- Fresh-button anti-misclick guard: stateful primary buttons ignore presses for `400ms` after appearing (`bar_anchor::widgets::Guard`, `GUARD`).

### Zero-scale spring physics
- Never animate a drawer or widget with GSK or CSS scale transforms. GTK re-rasterizes text at every new scale and Pango retains each scaled font for the process lifetime.
- `bar_anchor::motion::Spring` animates only translation, opacity, and a rounded clip rectangle:
  - `Motion::PANEL`: `from_reveal: 0.45`, `from_dx: 0.0`, `from_dy: 26.0` (oriented by `from_bar(edge)`), `stiffness: 340.0`, `damping: 24.0`.
  - `Motion::ROW`: `from_reveal: 1.0`, `from_dy: 12.0`, `stiffness: 420.0`, `damping: 26.0`.
  - `Motion::NUDGE`: `from_reveal: 1.0`, `from_dy: 4.0`, `stiffness: 600.0`, `damping: 18.0`.
  - `stagger(n)`: `70 + min(n, 24) * 26` ms.
  - Close animation: `170ms` quadratic ease-out with a `400ms` fallback timeout when frame callbacks pause.
- All motion respects `gtk-enable-animations` (and `prefers-reduced-motion: reduce` in `Signal Box`).
- `motion::tests::opening_never_scales` enforces the invariant by inspecting `RenderNode` transform categories.

### Keyboard-first and focus hygiene
- Every drawer wires `bar_anchor::keys::attach`:
  - `Esc`: step back one level (menu, detail, active filter), then close.
  - `Tab` / `Shift+Tab`: cycle visible tabs (does not walk focus through buttons).
  - `1`-`9` (top row or keypad): jump to visible tab by position.
  - `/`: focus the filter input in drawers that have one.
  - App letters: never fire when `Ctrl`, `Alt`, `Super`, `Meta`, or `Hyper` is held, and ignore key repeats via hardware key code (`keys::Held`).
  - `Press::yields_enter`: focused entries and activatable controls keep `Return` / `KP_Enter` so global handlers never steal clicks.
- Nothing is focused when a drawer opens.
- Clicking outside closes the drawer and lets the click land (`bar_anchor::outside`). Opening a drawer closes whichever other drawer is open (`bar_anchor::drawers`).
- Adopt `Tablet`'s anti-misclick guard on stateful primary buttons: ignore presses on a freshly rendered action button for `400ms` so a double-click cannot confirm a newly appeared destructive or connect action.

### 8-palette theme parity
- All surfaces render across all 8 palettes in `src/palette.rs`:
  - Dark (6): `Nord` (default), `Gruvbox`, `Catppuccin`, `Tokyo Night`, `Rose Pine`, `Kanagawa`.
  - Light (2): `Paper`, `Latte`.
- `palette::tests::text_is_readable_on_everything_for_all_themes` requires WCAG `>= 4.5:1` for text (`fg`, `bright`, `dim`, `go`, `caution`, `burn`, `stop`, `frost`) and `>= 3.0:1` for lamps and marks across every background (panel, worst-case alpha panel, tile, hover/active tab, selected tile, selected row, failed tile, menu, well, caution strip, stop strip).
- Compositor blur lives in Niri's `layer-rule`, not GTK `backdrop-filter` (GTK 4's Vulkan backdrop pass stalls the spring unfold). The user override `~/.config/bar-anchor/style.css` sets `window.drawer.scrim .panel { background: alpha(@ba_menu, 0.85); }`, keeping Nord text above `4.5:1` over a white window.
- Theme switches write `$XDG_STATE_HOME/lamproom/palette.css` and `theme.json` atomically; running GTK drawers, `Gantry`, and `Signal Box` hot-reload without restart.

## 3. Surface families (5-tier form taxonomy)

Lamproom is no longer just small bar popovers. Apps fall into five surface tiers that share one token language while scaling layout density to their job.

| Tier | Form | Size / scaling rule | Apps |
| :--- | :--- | :--- | :--- |
| 1 | **Bar host** | Floating 38px layer-shell pills; 3 lamp styles (`instruments`, `waybar`, `fresnel`), quiet-drawer accordion, 260ms hover-peek popovers | `Gantry` |
| 2 | **Standard anchored drawer** | `388-500px` base width; scales with `config::effective_width` (`<= 700px` auto-width cap); floor `400 * f` when `f > 1.0`, `320px` when `f < 1.0` | `Tannoy` (400), `Tablet` (400), `Coupler` (400), `Tender` (388), `Daypress` (404), `Layover` (420), `Logbook` (440), `Points` (440), `Telegraph` (440), `Roundhouse` (460), `Lineside` (460), `Signal Box` (460), `Freight` transfer drawer |
| 3 | **Expandable and wide boards** | `640-1180px` wide modes; exempt from `auto_width` above `700px` | `Switchyard` (640 / 680 plain), `Depot` (500 compact / 740 wide), `Timetable` (420 strip / wide timeline & month), `Waybill` (460 drawer / 1000-1080 board), `Concourse` (1120 / 1180 yard) |
| 4 | **Ephemeral overlays and portals** | Non-anchored or centered floating surfaces; minimal chrome, immediate escape | `Telegraph` notification popups, `Points` volume OSD, `Depot` polkit/portal dialogs, `Signal Box` `broker-dialog`, `Lineside` pinned shots |
| 5 | **Desktop windows** | Full application windows with opaque ground, multi-pane rails, and resize handles | `Freight` file manager & FileChooser portal, `Waybill` board window, `Switchyard` standalone window, `Lineside` Annotate |

Wide drawers (`<= 700px`) such as `Switchyard` (640px) still trigger `config::effective_width` at `scale = "large"` (`640 * 1.25 = 800px`). Account for that width on `1280px`-wide outputs.

## 4. Color tokens and surface elevation ladder

`bar-anchor/src/palette.rs` defines 21 `@ba_*` tokens, emitted into CSS by `palette::css_tokens()` and into `theme.json` for non-GTK consumers (`Signal Box`, `Waybill`, `Depot`). `bar-anchor/src/look.rs` exposes the live resolved values to Cairo drawing code via `Ink::of(widget)`.

### Complete `@ba_*` token reference (Nord defaults)

| Group | Token | Nord hex | Intended role |
| :--- | :--- | :--- | :--- |
| Surface | `@ba_well` | `#15171a` | Recessed ground strictly for logs, inputs, graphs, tables, and segmented tracks (not healthy list rows) |
| Surface | `@ba_rail` | `#181a1e` | Recessed navigation/chrome rail for wide boards, desktop windows, sidebars, topbars, and footer docks |
| Surface | `@ba_panel` | `#1e2024` (`0.96` alpha) | Legacy panel ground and secondary sub-surfaces (near-duplicate of `@ba_menu`) |
| Surface | `@ba_menu` | `#1f2226` | Primary floating `.panel` and `.menu` background in `look.css` |
| Surface | `@ba_tile` | `#2a2d32` | Raised cards (`.tile`, `.k-card`), keycaps, and secondary chips |
| Surface | `@ba_tile_hover` | `#33373d` | Hover state on tiles and active segmented controls |
| Surface | `@ba_track` | `#3a3e45` | Empty track of meters, levelbars, and scrubbers |
| Border | `@ba_border` | `#41464e` | Structural dividers, panel rim, inactive input/button borders |
| Border | `@ba_hint` | `#4b515b` | Key hint backing and dashed standby wire accents |
| Text | `@ba_bright` | `#eceeed` | Headings, active tabs, titles, keycap legends |
| Text | `@ba_fg` | `#c5c8c6` | Primary body copy |
| Text | `@ba_dim` | `#9ea6b2` | Subtitles, metadata, kickers, disabled-state labels (never use `@ba_idle` for text) |
| Text | `@ba_ink` | `#1b1d20` | **Foreground text only** on filled accent/status buttons, chips, and bars |
| Semantic | `@ba_accent` | `#88c0d0` | Selection rings, active tabs, focus outlines, primary buttons |
| Semantic | `@ba_frost` | `#88c0d0` | Healthy active link, tunnel, audio, or transfer |
| Semantic | `@ba_go` | `#a3be8c` | Healthy, passed, complete, confirmed switch |
| Semantic | `@ba_caution` | `#ebcb8b` | Attention, busy, waiting, warning, hold progress |
| Semantic | `@ba_burn` | `#e29980` | Active spend (`Tender`), captive portal (`Tablet`), warm alert |
| Semantic | `@ba_stop` | `#ea858e` | Failure, stale, broken, urgent alert |
| Semantic | `@ba_violet` | `#b48ead` | Calendar/local time (`Timetable`), locked/revoked (`Signal Box`), quiet/away |
| Semantic | `@ba_idle` | `#8a919c` | Non-text lamp dots, dashed standby strokes, muted meter fills |

### Hard rules
- **Never use `@ba_ink` as a surface background.** On `Paper` (`#faf7f0`) and `Latte` (`#f7f9fc`), `@ba_ink` is light paper intended for text inside dark filled buttons. Putting it on sidebars, topbars, statusbars, or switch knobs breaks light themes.
- **Tinted fill ceilings:** inside `.k-card.k-tint`, keep tint mixing `<= 0.08` against `@ba_tile` (`0.06` go/frost/caution, `0.07` burn/stop, `0` violet) so text stays `>= 4.5:1` on all 8 themes.
- **Badges inside tinted or selected containers:** switch to `background: transparent` (outline-only). Violet badges inside tinted/selected cards use `background: @ba_well` to clear `4.5:1` on Nord and Gruvbox.
- **Resolved token anomalies:**
  - `@ba_panel` (`#1e2024`) and `@ba_menu` (`#1f2226`) remain near-duplicates for backwards compatibility while `@ba_rail` (`#181a1e`) now owns dedicated wide-board and window chrome.
  - `BURN` parity: `bar-anchor/src/palette.rs` defines `BURN` as `#e29980` for WCAG text contrast; `lamproom-brand/tokens/palette.json` mirrors `burn: #e29980` (with `markBurn: #d08770` for non-text icons/lamps) and enforces both `RAIL` and `BURN` in `scripts/check.py`.

### CSS override load order (`bar_anchor::look::install`)
1. `PRIORITY_APPLICATION`: `@ba_*` tokens + `look.css` + `config::override_css()` (scale & alpha).
2. `PRIORITY_APPLICATION + 1`: app `style.css` (only app-specific widgets, `@ba_*` tokens only).
3. `PRIORITY_APPLICATION + 2`: `$XDG_STATE_HOME/lamproom/palette.css` (active theme, auto-watched).
4. `PRIORITY_APPLICATION + 3`: runtime `look::set_font()` provider.
5. `PRIORITY_USER`: `~/.config/bar-anchor/style.css` (every drawer, auto-watched).
6. `PRIORITY_USER + 1`: `~/.config/<app>/style.css` (one app, auto-watched).

## 5. Typography and scaling contract

- **Root `px` size lives solely on `window.drawer`.** `config::Scale` drives it:
  - `default`: `13px` (`1.0x`)
  - `comfort`: `15px` (`1.15x`)
  - `large`: `16px` (`1.25x`)
  - `custom`: `0.8x` to `1.6x`
- **App stylesheets use `em` exclusively** and omit manual `.scale-comfort` / `.scale-large` overrides. (Until `bar-anchor v0.15` finishes migrating older apps, keep any legacy `px` rules strictly synchronized with `config::override_css()`.)
- **Singular monospace voice:** All drawers use one monospace family (`PragmataPro Liga` in local user config, `monospace` fallback in public repos and CI). The sole intentional exception is `Daypress`'s `.species-latin` botanical plate italic serif.
- **Ligatures on by default:** `PragmataPro Liga` ligatures stay enabled everywhere by default. For copyable or security-sensitive command strings where distinguishing `--` from a joined dash matters, `.k-literal` (`font-feature-settings: "liga" 0, "calt" 0`) is available strictly opt-in.
- **5-step `em` hierarchy** (declared on text nodes only, never containers):
  - `.k-micro`: `0.82em` (kickers, badges, keycaps; floor `0.81em` / `10.4px` at `1.0x`)
  - `.k-meta`: `0.90em` (subtitles, secondary values, `@ba_dim`)
  - `.k-body`: `1.00em` (body copy, row titles)
  - `.k-title`: `1.15em` (card titles, section heads)
  - `.k-hero`: `1.55em` (primary numeric readouts, `tnum`)
- **Tabular numerals:** apply `.num` (`font-feature-settings: "tnum"`) to every clock, countdown, percentage, byte rate, counter, and right-aligned metric.
- **Local font note:** public repos and docs use self-hosted `IBM Plex Sans` and `IBM Plex Mono` (`Lamproom/brand/fonts`). `PragmataPro Liga` stays in local user config only (`~/.config/bar-anchor/style.css`).

## 6. Layout, spacing, radius, and shell anatomy

### Standard drawer stack
1. `widgets::Header`: built-in `16x16` Cairo Fresnel vector `lens` (automatically falls back to `lamp` if an app sets a custom glyph, or hides via `set_lens(false)` for custom Cairo marks like `Depot`), ALL-CAPS `.brand` (`letter-spacing: 2px`), optional ellipsized `.sub` state line, right-aligned semantic `.chip` pill (`border-radius: 999px`).
2. `widgets::Tabs`: Direction A underline tab rail (`1-9`, `Tab`/`Shift+Tab`, `border-bottom: 2px` active indicator). Use `scroll = true` and `set_compact(true)` when more than 4 tabs share a `400px` drawer.
3. `widgets::Notice`: single collapsible slot prioritizing `Flash` (`4s` info / `8s` error) > `Offline` (amber banner) > `Standing` (config errors).
4. Optional filter/search entry (`entry.search`).
5. `kit::scroll_body`: vertically scrolling body with automatic `↓ more` bottom overlay cue (appears only when content extends below the viewport).
6. Footer: `kit::footer_hints` (wrapping `WrapBox` of `.key` caps and short verbs). Avoid single-line `Footer::set_hints` when more than 4 hints appear in a `<= 440px` drawer; it clips.

### Radius and spacing tokens
| Surface | Current `look.css` value |
| :--- | :--- |
| Floating `.panel` | `border-radius: 16px`, `padding: 12px 12px 0 12px`, `border: 1px solid @ba_border` |
| `.menu` popover | `border-radius: 11px`, `padding: 6px` |
| `.tile` / `.k-card` | `border-radius: 11px`, `padding: 9px 10px` (`.tile`) / `10px 11px` (`.k-card`) |
| `.row` / `.k-row` | `border-radius: 9px`, `padding: 6px 9px` (`.row`) / `7px 9px` (`.k-row`) |
| `.well` / `.strip` / `.k-*-well` | `border-radius: 8px`, `padding: 6px 8px` (or `6px 9px`) |
| Buttons (`.actions button`, `flat-chip`) | `border-radius: 7px` |
| Badges, keycaps (`.badge`, `.k-badge`, `.hint`, `.key`) | `border-radius: 5px`, em-scaled asymmetric vertical padding (`0.16em 0.48em 0.12em` or `0.24em 0.55em 0.16em`) for tall-cap fonts |
| Status chips, switch tracks, meter bars | `border-radius: 999px` |

### Card emphasis ladder (`kit::Emphasis`)
- `Quiet`: neutral `@ba_tile` with no outer border noise. Use for healthy secondary info.
- `Outline`: stronger semantic border (`alpha(..., 0.72)`), no fill tint.
- `Tint`: subtle tint (`<= 0.08`, `0` on violet) with a crisp `3px` left semantic status rail (`border-radius: 4px 11px 11px 4px`). Reserve for active trouble, waiting asks, or warnings.
- `Selected`: `@ba_accent` border + subtle accent mix (`0.08` card, `0.06` standalone `k-row`, `0.12` + `3px` inset bar on `.row.selected`).
- Nested `.k-row` items inside `.k-card` drop box borders and use `1px` `alpha(@ba_border, 0.42)` top hairlines instead of nested boxes. Standalone `.k-row` outside `.k-card` stays bordered.

### Width discipline and stale-data behavior
- Drawers never widen for long external text (AP names, errors, paths, agent commands). Use `kit::ellipsized` (with tooltip), `kit::wrapped`, `WrapBox` for pill strips, and `max_width_chars: 18` on right-aligned row values.
- `kit::assert_width_fit` verifies minimum width fits the panel cap at both default and large scale.
- When a daemon disconnects or stops sending snapshots, add `.stale-data` to `.panel` (fades tiles/rows to `opacity: 0.45`), show the `Notice` offline strip, freeze clocks, and disable mutation buttons.

## 7. Component kit and graduation queue

### Canonical primitives in `bar-anchor v0.15.0`
- `widgets`: `label`, `wrapped`, `clear`, `key_badge`, `empty`, `Status`, `Header` (with vector Fresnel `lens`), `Tabs` (underline rail), `Notice`, `Footer`, `Guard` (`400ms`), `Hold`, `hold_bar`, `Again`, `Spark`, `meter`, `set_meter`.
- `kit`: `WrapLayout` / `WrapBox`, `Emphasis`, `label`, `ellipsized`, `wrapped`, `card`, `heading`, `badge`, `badge_row`, `section_kicker`, `Mark`, `mark_row`, `mark_row_detail`, `kv`, `list_row`, `SwitchHandle`, `switch_row`, `scroll_body`, `footer_hints`, `chord_chip`, `confirm_button`, `segmented`, `filter_chips`, `fold`, `slider`, `FlowEdge`, `flow_column`, `flow_node`, `flow_canvas`, `legend_bar`, `table_grid`, `assert_font_floor`, `assert_width_fit`, `has_hex_color`.
- Shared CSS utilities in `look.css`: `.k-micro`, `.k-meta`, `.k-body`, `.k-title`, `.k-hero`, `.k-literal`, `.k-rail`, `.k-overlay-card`.

### Remaining graduation items
| Pattern | Duplicated in | Target primitive |
| :--- | :--- | :--- |
| OSD / floating popup shell | `telegraph` (`.popup`), `points` (`.pop`), `depot-polkit` (`.auth`) | Migrate onto `look.css` `.k-overlay-card` |
| Wide-board rail and inspector | `waybill`, `concourse`, `freight` | Adopt `@ba_rail` (`.k-rail`) and shared `kit::shell_rail` helper |

## 8. Cross-lamp pattern comparison and drift matrix (2026-12-30)

### 19-app audit matrix

| App | Code | `bar-anchor` | Tier & base width | CSS lines | `kit` | Font units | Notable drift flags |
| :--- | :--- | :--- | :--- | ---: | :--- | :--- | :--- |
| `tannoy` | `LR-11` | `v0.10.0` | T2 drawer `400` | 124 | partial (no `kit::` calls in board) | `px` + `.scale-*` (16 rules) | `8px` dot, `10px` kicker, no `Tabs` (single view) |
| `roundhouse` | `LR-01` | `v0.9.0` | T2 drawer `460` | 247 | `footer_hints` only | `pt` (no `.scale-*`) | Title Case `Roundhouse`, uses `pt` instead of `em`, custom `.card`/`.fold` |
| `switchyard` | `LR-02` | `v0.9.0` | T3 wide `640` (`680` plain) | 323 (+9 waybar) | `footer_hints` only | `px` + `.scale-*` (60 rules) | No `Header::new`, `9px`/`10px` text, 6 hex colors in `contrib/waybar/style.css` |
| `waybill` | `LR-03` | `v0.9.0` | T2/T3/T5 `460` / `1000-1080` | 719 | none | `px` + `.scale-*` (90 rules) | Custom underline tabs, heavy bespoke CSS, no `kit` |
| `credential-broker` (`Signal Box`) | `LR-04` | Go (IPC parity) | T2 drawer `460` / T4 dialog | 971L HTML | N/A (WebKitGTK) | JS-scaled `px` | Missing `--burn` CSS default in `:root`, separate CSS mirror |
| `tablet` | `LR-05` | `v0.12.0` | T2 drawer `400` | 38 | **full `bar_anchor::kit`** | **`em` (0 `.scale-*`)** | Reference implementation; minor legacy `.card`/`.t-label` aliases left |
| `logbook` | `LR-06` | `v0.9.0` | T2 drawer `440` | 125 | none | `px` + `.scale-*` (12 rules) | **Bug: undefined `@ba_ok` token** (`style.css:65`), `10px` labels |
| `tender` | `LR-09` | `v0.8.0` | T2 drawer `388` | 155 | none | `px` + `.scale-*` (16 rules) | Oldest tag (`v0.8.0`), `10px` abbr/lane labels |
| `points` | `LR-16` | `v0.10.1` | T2 drawer `440` / T4 OSD | 145 | none | `px` + `.scale-*` (8 rules) | Custom `.card`, `.flat-chip` overrides `look.css` radius to `999px` |
| `coupler` | `LR-15` | `v0.9.0` | T2 drawer `400` | 419 | partial (`WrapBox`) | **`em` (0 `.scale-*`)** | Mirrors `.k-*` CSS locally instead of upgrading to `v0.12+` |
| `telegraph` | `LR-14` | `v0.10.0` | T2 drawer `440` / T4 popup | 97 | none | `px` + `.scale-*` (10 rules) | Has `liga 0, calt 0` (good pattern to graduate), `10px` popup app tag |
| `lineside` | `LR-17` | `v0.10.1` | T2 `460` / T4 pin / T5 annotate | 126 | none | `px` + `.scale-*` (14 rules) | `10px` redact chip, uses `alpha(black, ...)` / `white` on pins |
| `layover` | `LR-07` | `v0.10.0` | T2 drawer `420` | 277 | partial | `px` + `.scale-*` (60 rules) | **Hex `#000`/`#f0a040`**, **`@ba_ink` switch knob**, `9px`/`10px` text |
| `daypress` | `LR-08` | `v0.8.0` | T2 drawer `404` | 231 | partial | `px` + `.scale-*` (24 rules) | Oldest tag (`v0.8.0`), `10px` tags/counts, local `.card` |
| `depot` | `LR-20` | `v0.13.0` | T2/T3 `500` / `740` + T4 polkit | 792 (+44 polkit) | **forked `src/kit.rs` (633L)** | mixed `px` + `em` (12 `.scale-*`) | **633L duplicate `kit.rs`**, **`@ba_ink` switch knob**, `9px-10.3px` text, `Notice` unused |
| `concourse` | `LR-18` | `v0.10.1` | T3 wide `1120` / `1180` | 724 | `footer_hints` only | unscaled `px` | No `Header::new`, no `.scale-*`, `9px`/`10px` rail alerts |
| `freight` | `LR-22` | `v0.13.0` | T2 drawer / T5 window & chooser | 338 | none | unscaled `px` | **`@ba_ink` chrome bg (`:24,:98,:213`)**, bespoke `.fr-*` CSS, zero scale support |
| `timetable` | `LR-10` | `v0.10.1` | T2/T3 `420` / wide | 277 | none | `px` + `.scale-*` (40 rules) | `9px`/`9.5px`/`10px` strip ticks & calendar cells, custom `.card` |
| `gantry` | `LR-19` | `v0.13.0` | T1 bar host (`38px`) | Rust-gen CSS | N/A (bar host) | config-driven | Uses `bar_anchor::palette` directly; owns hover-peek popovers |

### 12 concrete drift clusters

1. **Undefined token in `logbook`:** `logbook/crates/logbook-board/src/style.css:65` references `@ba_ok`, which does not exist in `palette.rs` (the token is `@ba_go`). Tracked in `logbook v0.9.0`.
2. **`@ba_ink` used as dark background chrome:** `freight/crates/freight-board/src/style.css:24,98,213` paints `.fr-topbar`, `.fr-sidebar`, and `.fr-statusbar` with `@ba_ink`. `depot/crates/depot-board/src/style.css:44` and `layover/crates/layover-board/src/style.css:23` paint checked switch knobs with `@ba_ink`. Fixed in Phase 0 (`freight v0.1.1`, `layover v0.8.4`, `depot v0.8.2`).
3. **Brand `BURN` mismatch:** `bar-anchor/src/palette.rs` sets `BURN` to `#e29980`; `lamproom-brand/tokens/palette.json` previously set it to `#d08770`, and `scripts/check.py` omitted `BURN`. Fixed in Phase 0 (`lamproom-brand` syncs `burn: #e29980`, `markBurn: #d08770`, and `rail: #181a1e`).
4. **Signal Box maintenance mode:** `credential-broker` (`LR-04`) is in maintenance mode; its `ui.html` does not reference `--burn`, so the absent `:root` default causes no visible bug.
4. **`depot` duplicates `bar_anchor::kit`:** `depot/crates/depot-board/src/kit.rs` is a 633-line fork of `Tablet`'s kit alongside duplicated `.k-*` CSS in `style.css` (792L), even though `depot` already pins `bar-anchor v0.13.0`.
5. **`freight` reinvents the entire CSS layer:** Built directly on `bar-anchor v0.13.0`, `freight/crates/freight-board/src/style.css` defines 338 lines of bespoke `.fr-*` classes with zero `kit` calls, zero `em` sizing, and zero scale rules.
6. **`bar-anchor` tag fragmentation:** Apps span six tags from `v0.8.0` (`tender`, `daypress`) through `v0.9.0` (`roundhouse`, `switchyard`, `waybill`, `logbook`, `coupler`), `v0.10.x` (`tannoy`, `telegraph`, `layover`, `points`, `lineside`, `concourse`, `timetable`), `v0.12.0` (`tablet`), and `v0.13.0` (`depot`, `freight`, `gantry`). Only `tablet` uses `bar_anchor::kit` in full.
7. **Five incompatible font-scaling strategies:**
   - Pure `em` scaling automatically with `window.drawer`: `tablet`, `coupler`.
   - Hand-maintained `px` + `.scale-comfort`/`.scale-large` CSS overrides (~350 duplicate lines across 11 apps): `tannoy`, `switchyard`, `waybill`, `logbook`, `tender`, `points`, `telegraph`, `lineside`, `layover`, `daypress`, `timetable`.
   - `pt` units relying on desktop text scaling: `roundhouse`.
   - Mixed `em` + `px` + `.scale-*`: `depot`.
   - Unscaled fixed `px`: `concourse`, `freight`. (And JS-generated `px` in `Signal Box`.)
8. **Sub-floor font sizes (`< 10.4px` at `1.0x`):** Present in `tannoy` (`8px`, `10px`), `switchyard` (`9px`, `10px`), `layover` (`9px`, `10px`), `concourse` (`9px`, `10px`), `timetable` (`9px`, `9.5px`, `10px`), `depot` (`9px`-`10.3px`), `logbook` (`10px`), `tender` (`10px`), `telegraph` (`10px`), `lineside` (`10px`), `daypress` (`10px`), `freight` (`10px`).
9. **Hardcoded hex colors:** `layover/crates/layover-board/src/style.css:121,276` (`#000`, `#f0a040`) and `switchyard/contrib/waybar/style.css:3-9` (6 Nord hexes).
10. **Shell chrome inconsistency:** `Roundhouse` uses Title Case (`Header::new("Roundhouse")`) while every other `Header::new` caller uses ALL-CAPS; `switchyard`, `concourse`, `freight`, and `waybill` (wide mode) omit or bypass `Header::new`; tabs split between rounded pill buttons (`look.css`) and underline rails (`waybill`, `concourse`); footers split between single-line `Footer::set_hints` (clips past 4 hints on narrow drawers) and wrapping `kit::footer_hints`.
11. **Control fragmentation:** Three distinct `gtk::Switch` skins (`look.css` green `36x20`, `depot`/`layover` accent `30x16` with `@ba_ink` knob), five segmented control styles, three destructive button styles (filled `@ba_stop`, outlined `@ba_stop`, alpha tint), and parallel `.tile`/`.row`/`.badge` vs `.k-card`/`.k-row`/`.k-badge` class families.
12. **Ligature policy:** Ligatures stay ON everywhere by default (`PragmataPro Liga`). `telegraph`'s existing `liga 0, calt 0` override on `.summary, .body` is optional; `.k-literal` is the shared opt-in helper for copyable command strings.

## 9. Drift audit checklist

Run this checklist when adding a lamp, upgrading a `bar-anchor` tag, or reviewing a UI change:

1. Pins latest `bar-anchor` tag (or documents why held back).
2. Zero hex literals in board CSS/Rust (`kit::has_hex_color` returns `None`).
3. Only `@ba_*` tokens defined in `src/palette.rs` are referenced (no typos like `@ba_ok`).
4. `@ba_ink` appears only as foreground `color:` on filled accent/status controls, never as `background:`.
5. All font sizes in app CSS use `em` (no `px`, no `pt`, no manual `.scale-comfort` / `.scale-large` blocks).
6. No visible text resolves below `0.81em` / `10.4px` at `1.0x` (`kit::assert_font_floor`).
7. Font sizes are declared on text nodes only, not on wrapper containers.
8. Numeric readouts, clocks, counts, and tables apply `.num` (`tnum`).
9. Ligatures remain ON by default; apply `.k-literal` only where literal hyphen/arrow verification is required.
10. Uses `bar_anchor::kit` primitives (`card`, `badge`, `list_row`, `mark_row_detail`, `kv`, `switch_row`, `scroll_body`, `footer_hints`) instead of local forks.
11. Header brand string uses ALL-CAPS, carries a live state chip, and hides/dims cleanly when healthy.
12. `kit::assert_width_fit` passes at both `Scale::Default` and `Scale::Large`.
13. Offline/stale daemon state applies `.stale-data`, shows `Notice::set_offline`, stops clocks, and disables mutations.
14. Switches confirm via `SwitchHandle::sync` only; keyboard wiring uses `bar_anchor::keys::attach` and `Press::yields_enter`.
15. Visually checked in both `Nord` (dark) and `Paper` (light) with zero clipping, outline-only badges inside tinted cards, and readable contrast.

## 10. Locked v2.0 decision and rollout status

Status: `[LOCKED - v2.0]` (2026-12-30).

Selected direction: **Direction A (refined signal kit, singular monospace with ligatures ON)** plus three structural additions:

1. **`@ba_rail` token** (`#181a1e` Nord, plus all 7 sibling themes) for wide boards, desktop windows, sidebars, topbars, and docks.
2. **Cairo vector Fresnel `Header.lens`** (with automatic fallback to `lamp` for custom domain glyphs and `set_lens(false)` for custom Cairo marks like `Depot`).
3. **Tighter recessed-well rule:** `@ba_well` is reserved for inputs, graphs, logs, tables, and segmented tracks; nested `.k-row` items inside `.k-card` use hairline top dividers with no inner box border.

Typography choice: single monospace face (`PragmataPro Liga` locally, `monospace` fallback in CI/public repos) with ligatures ON globally and the 5-step `em` scale (`.k-micro` / `.k-meta` / `.k-body` / `.k-title` / `.k-hero`). `Daypress` keeps italic serif on `.species-latin` botanical plates as a deliberate exception.

### Rollout status
- **Phase 0 (bug fixes):** `lamproom-brand` (`RAIL` + `BURN` parity), `freight v0.1.1` (`@ba_rail` + `em`), `layover v0.8.4` (hex removal + shared switch CSS), `depot v0.8.2` (`set_lens(false)` + shared switch CSS). `logbook` `@ba_ok` fix handled in `logbook v0.9.0`.
- **Phase 1 (`bar-anchor v0.15.0`):** `@ba_rail`, `Ink::rail`, `Header.lens`, `widgets::Guard`, Direction A underline tabs and hairline/left-rail card styling, 5-step `em` utilities, `.k-literal`, `.k-rail`, `.k-overlay-card`, and graduated `kit::{chord_chip, confirm_button, segmented, filter_chips, fold, slider}`.
- **Phase 2 (queued):** Migrate remaining `v0.8`-`v0.10` apps and `logbook` onto `v0.15.0`, replace per-app `.scale-*` CSS with pure `em`, and retire `depot`'s forked `kit.rs`.
- **Phase 3 (queued):** Move `Switchyard`, `Waybill`, and `Concourse` wide chrome onto `@ba_rail` and shared scale rules.
