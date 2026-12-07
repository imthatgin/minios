# Minios

A small operating system for the **Seeed Studio reTerminal Sticky** — a card-sized
ESP32-S3 device with an 800×480 touch e-ink display. The entire OS is written in
Rust from the reset vector; apps are packaged Lua experiences; the device is
managed entirely from its own screen. No phone, no companion app, no Linux
underneath.

This document is the working design. The scaffold in this repository implements
M0 (see the roadmap).

---

## 1. Goals and constraints

| Requirement | Consequence in this design |
| --- | --- |
| Exclusively Rust codebase | Bare-metal `no_std` firmware on `esp-hal`. The only non-Rust in a boot image is Espressif's radio blob, which every ESP32 firmware uses and which no stack can avoid. |
| Managed entirely from the screen | Settings, Wi-Fi onboarding (with on-screen touch keyboard), app installs and sideloading are all on-device. Sideload via microSD. |
| Modular, simple, self-contained | Small crates with one job each, a single `Hal` trait as the platform seam, no async runtime, no OS services we don't own. |
| Simulator-first development | The OS core compiles unchanged on the host; the simulator swaps the `Hal` implementation for a virtual device. Headless mode gives deterministic, scripted regression runs. |
| Apps in Lua, simple but flexible | One small event/lifecycle API over drawing, power, networking, storage and sensors. Apps are sandboxed with hard CPU-fuel and memory budgets. |

## 2. Target hardware

Seeed Studio reTerminal Sticky (SKU 100056818), verified against the official
hardware overview, the `Seeed-Projects/OSHW-reTerminal-Sticky` repository and
the community development guides (Nov 2026):

| Subsystem | Details |
| --- | --- |
| SoC | ESP32-S3, dual-core Xtensa LX7 @ 240 MHz |
| Memory | 32 MB QSPI flash, 8 MB octal PSRAM @ 80 MHz |
| Display | 3.97" e-paper, 800×480, 235 ppi, 4-level grayscale. Controller is **SSD1677 or SSD2677** (production changed mid-2026; firmware must auto-probe) |
| Touch | GT911 capacitive controller (typically 0x5D/0x14), dedicated I²C bus |
| Sensors | SHT40 temp/humidity (0x44), LSM6DS3TR-C 6-axis IMU (0x6A), PCF8563 RTC (0x51) |
| Power | 750 mAh Li-ion, BQ27220 fuel gauge (0x55), BQ25616 charger |
| Audio | PDM microphone, PWM buzzer |
| Storage | microSD, **shares the SPI2 bus with the display** |
| Wireless | 2.4 GHz Wi-Fi 4, BLE 5.0 |
| Inputs | 3 buttons: AI/Power (GPIO4), UP (GPIO5), DOWN (GPIO6), active low |
| USB | USB-C via CH343P UART bridge (serial console + flashing) |

### Pin map

| Bus | Signals |
| --- | --- |
| Display SPI2 | SCK 13, MOSI 14, CS 15, DC 16, RST 17, BUSY 18, EN 47 |
| microSD SPI2 (shared) | CS 8, MISO 12, card power EN 10, detect 11 |
| Touch I²C0 | SDA 3, SCL 2, INT 21, RST 41, EN 42 |
| Sensor I²C1 | SDA 1, SCL 0; IMU INT 7 |
| Mic PDM | CLK 19, DATA 20 |
| Buzzer | PWM 48 |
| Power tree | main-power hold 45, power lock 46, charger EN 39 (active low), VIN detect 9 |
| UART | TX 43, RX 44 (to CH343P) |

Reference material for driver bring-up: `Seeed-Projects/OSHW-reTerminal-Sticky`
(official schematic, ESP-IDF examples with working panel waveforms for both
controllers), the Seeed sticky docs site, and community pages (OpenELAB guide,
cagataycali/sticky-the-reterminal). Our drivers are fresh Rust, but panel LUT
tables and init sequences can be ported from those examples — they are data, and
they are the single most hardware-fickle part of M1.

## 3. What the hardware dictates

The Sticky is an MCU, not a Linux box. Two properties shape the whole design:

**E-ink inverts the UI model.** A repaint is an expensive, visible, physical
event (~260 ms to ~1.5 s), not a frame in a loop. The screen *retains* its last
image with zero power. So Minios has no render loop at all. Apps draw "cards"
into a canvas and declare themselves dirty; the kernel decides when and how hard
to repaint: coalescing bursts, choosing full/partial/grayscale modes, and paying
for a periodic full clear to burn off ghosting. The display policy is an OS
service, like a window manager crossed with a scheduler.

**Power is a lifecycle, not a battery icon.** The natural session is: wake on
input → burst of interaction → sleep, leaving the last image on the screen.
Scheduled content (weather, clock) means the RTC wakes the system, the app
redraws once, and it sleeps again. Battery life is a function of how many
refreshes and radios you schedule — so wakeup scheduling is an OS service too,
not an app free-for-all.

## 4. Architecture

```
                 ┌────────────────────────────┐
   apps (Lua) ──▶│ minios-script (VM seam)    │ M3: piccolo backend
                 └─────────────┬──────────────┘
                               │ App trait
                 ┌─────────────▼──────────────┐
                 │ minios-kernel               │ event loop · refresh policy
                 │  (no_std + alloc)          │ power state machine · AppCtx
                 └───────┬──────────────┬─────┘
                         │              │
             ┌───────────▼───┐   ┌──────▼─────────┐
             │ minios-hal    │   │ minios-gfx     │ gray8 canvas · text
             │ (Hal trait)   │   │ (no_std)       │ Plane2 4-level + dither
             └───────┬───────┘   └──────▲─────────┘
                     │                  │
        ┌────────────▼───────┐  ┌───────┴─────────┐
        │ firmware/sticky    │  │ minios-eink     │ refresh modes · panel
        │ esp-hal drivers     │  │ (no_std)        │ command layer (M1)
        │ (xtensa, own ws)   │  └─────────────────┘
        └────────────────────┘

        ┌────────────────────┐
        │ minios-sim (std)   │ host binary; SimDevice implements Hal;
        │ windowed + headless│ winit + softbuffer window, BMP snapshots
        └────────────────────┘
```

Dependency rules:

- `minios-gfx` and `minios-eink` are leaves; they know nothing about anything else.
- `minios-hal` depends only on `gfx`/`eink` types and defines the *platform seam*.
- `minios-kernel` depends on `hal`, `gfx`, `eink`. It never touches `esp-hal`.
- `minios-sim` and `firmware/sticky` each implement `Hal`; nothing depends on them.
- The device never links `std`; the host never emulates the CPU. The kernel is
  the same code in both places.

The kernel is deliberately **synchronous**: a priority-free event queue, a timer
wheel, and cooperative dispatch. No async runtime, no threads in the OS core.
This keeps the loop deterministic (testable in the headless simulator to the
millisecond), tiny, and a natural fit for driving Lua coroutines later. The
ESP32-S3's second core is reserved for the network stack (M4), not the UI.

## 5. E-ink refresh policy (kernel)

Modes, with starting-point durations to be re-measured on real panels in M1:

| Mode | Cost | Use |
| --- | --- | --- |
| `FullMono` | ~600 ms | Default repaint; clears ghosting |
| `FullGray` | ~1.5 s | Content with grayscale/photos |
| `Partial` | ~260 ms | Fast interactive updates; accumulates ghosting |

Policy (implemented):

1. Apps call `ui.invalidate(mode)`. The kernel notes the request and the
   *latest* dirty time.
2. **Quiesce window** (~280 ms): input bursts coalesce into one repaint. Ten
   taps in a second = one repaint, not ten.
3. **Ghost budget**: after N partials (6 to start), the kernel silently
   upgrades the next repaint to `FullMono`, even if the app asked for partial.
   Apps request; the kernel decides.
4. First paint after boot is always full.
5. **Dirty rects** (shipped): the kernel keeps the last committed plane and
   diffs it against the new one. A partial refresh sends only the bounding
   rect of changed pixels — and if that rect covers ≥ 60 % of the screen it
   upgrades to the full window (fragmented diffs cost more than a full
   window). An explicit full mode always passes through unchanged, because a
   user-requested gray repaint is a ghost-clearing gesture, not content.
6. **No-op partials are skipped entirely**: if a partial request produces
   zero changed pixels, the panel is never touched — interaction still
   counts as activity, so the idle timer is not cheated.

## 6. Power lifecycle (kernel)

```
        input / wake                 idle timeout (12 s, tunable)
Awake ─────────────────▶ handles events ───────────────▶ Asleep
  ▲                                                       │
  └────────── touch / button / RTC alarm (M2) ◀───────────┘
```

- `Hal::enter_sleep` is the device hook. On hardware, M1 uses **light sleep**
  (RAM retained, GPIO wake on touch INT/buttons/timer — the event loop simply
  resumes). M2 moves scheduled-idle to **deep sleep** (wake = reboot; kernel
  rehydrates from RTC + flash, e-ink still shows the last image, so the user
  never sees a boot).
- The e-ink panel holding content costs nothing; "always-on display" is the
  *default state of an idle Minios device*, not a feature flag.
- `Battery` (percent, charging, mV from the BQ27220) is first-class in every
  app's render context, and the launcher shows it, because it is the budget
  every app spends.
- **Wall-clock time lives in the HAL** (`Hal::clock_s`, seconds of day): the
  simulator derives it from its virtual clock, the device will read it from
  the PCF8563 RTC at M1. Apps see `sys.clock_s()`; uptime is separate.

Battery targets from Seeed: ~1 week typical use; "several months" static
saver mode. The simulator's drain model keeps us honest between hardware
sessions: awake 40 mA, light-sleep 0.8 mA, per-refresh cost 0.12 / 0.35 /
0.04 mAh (mono / gray / partial), charging at 120 %/h against the 750 mAh
cell. Every scripted run reports mAh spent, so "how many refreshes can this
app afford" is a regression-tested number, not a guess.

## 7. Simulator (`minios-sim`)

The "virtualized device": the *same kernel and app code*, with `SimDevice`
implementing `Hal`.

**Windowed mode** — a winit window draws the 800×480 panel plus a control rail
with the three physical buttons (clickable), battery %, and sleep state.
Mouse = touch. Keyboard:

| Key | Action |
| --- | --- |
| click panel | touch |
| click UP / AI / DOWN | physical buttons |
| arrows / space | UP / DOWN / AI |
| 1–9, 0 | battery 10–100 % |
| c | toggle charging |
| s | BMP snapshot |
| q / Esc | quit |

**E-paper physics model**: full refreshes settle to the exact target; partial
refreshes migrate only ~80 % toward the target, leaving realistic ghost residue
(the tab bar in the shell snapshots shows the exact two-step fade math: a
black tab turns 207, then 246 under successive partials). Ghosting becomes
visible in the simulator the same way it appears on hardware — the point is
that apps and refresh policy get judged against it from day one.

**Battery model**: the device drains by state (awake / asleep) and by
refresh mode, deterministically on the virtual clock. Headless runs report
`battery: NN% (X mAh spent)`; windowed runs drain on wall time, `c` toggles
charging, and `t` advances the clock by an hour.

**Input model**: mouse = touch; `swipe(x0, y, x1, y)` injects gesture
sequences in scripts, driving the same `kit.swipe_guard` logic the shell
uses for page navigation.

**Headless mode** (`--headless`): the wall clock is replaced by a deterministic
virtual clock advanced by the test script; the pipeline runs boot → tap →
grayscale request → sleep → wake, writing BMP snapshots at each stage and
asserting the refresh count. This exact script runs in `cargo test` as the
scaffold's end-to-end regression.

Roadmap for the sim: battery drain model with per-mode current draws (→ mAh
estimate per scripted session), virtual Wi-Fi networks, sensor value injection,
fault injection (SD removal, radio drop, storage full), and record/replay of
real input sessions.

## 8. Scripting engine — decision record

Requirements: bare metal (`no_std`) + exclusively Rust + runs untrusted,
user-installable apps.

| Option | Verdict |
| --- | --- |
| `mlua` (PUC Lua 5.4 in C) | **Not viable bare-metal.** mlua's `no_std` support has been an open issue since 2021 (still open as of Mar 2026); C Lua needs a hosted libc. It pairs only with the ESP-IDF/FreeRTOS (std) path, which puts our OS on top of someone else's C platform — and Espressif has moved their std crates to community support. |
| Hand-rolled mini-Lua | Purest, but months of language work and subtle-bug risk before a single app runs. Rejected; revisit only if piccolo collapses. |
| **`piccolo`** | **Chosen for M3.** Pure-Rust, stackless Lua 5.4-compatible VM. Revived 2025, actively developed through 2026 (string patterns, `format`, coroutines, metatables, goto all landed). Sandbox-first by design: `Executor` **fuel** bounds CPU per callback and the GC tracks heap, giving us the OS-level budgets Lua never had. Real-world signal: the Lux package manager adopted it in 2026 to run untrusted rockspecs with >99 % luarocks compatibility. |

Risks and mitigations:

- **`no_std` is not merged upstream.** Two working patch sets exist
  (kyren/piccolo#113 by a collaborator, #136 by the Firefly Zero developer,
  both referencing working builds). M3 = vendor a patched fork into
  `third_party/` (or a maintained fork if one emerges) and run *that same fork*
  on the host too, so sim and device share one VM. The no_std PRs already move
  `io`/`os` stdlib behind features we want off anyway — a sandbox plus.
- **Pre-1.0 API churn** → the `minios-script` seam (below) contains the blast
  radius; only one crate ever names a VM type.
- **Float/math gaps in `no_std`** → `libm` if apps need it; `math.random` gets a
  getrandom custom backend seeded from the ESP32-S3 RNG.
- **Performance** on a 240 MHz LX7: fine for card-sized apps; fuel budgets mean
  a runaway app gets paused, not the OS.

**The seam** (`minios-script`): `ScriptVm` (load package, sandbox budget),
`Budget { fuel, heap_bytes, draw_commands }`, `Manifest`. A `LuaApp` adapter
implements the kernel's `App` trait on top of the VM, so the kernel never knows
what language apps are written in. If mlua ever ships `no_std`, swapping
backends is one crate.

### Status — M3-early (host backend, shipped)

The scaffold runs real Lua apps in the simulator via `minios-script`'s
`piccolo` feature:

- **piccolo 0.3.3 from crates.io**, `Lua::core()` stdlib — base, coroutine,
  math, string, table. **No `io`, no `os`**: the sandbox is the constructor.
  (0.3.3 predates `string.format` / pattern matching; system apps avoid them
  until the vendored fork brings those impls, or we expose `ui.format` from
  Rust.)
- The **render ctx is a command buffer**: `on.render(c)` receives a table of
  static callbacks that append `DrawCmd`s (in `minios-gfx`), which Rust replays
  onto the canvas after the handler returns. No `unsafe`, no borrows across
  the VM boundary, and drawing is countable — the first enforced budget is a
  draw-command cap; a Lua error or budget breach kills the app and shows a
  Rust-rendered error card. The kernel keeps running, always.
- **Fuel and heap caps** arrive with the device fork (the published 0.3.3
  fuel API pairs poorly with `Lua::execute`; the fork pins it properly).
  `Budget { fuel, heap_bytes, draw_commands }` is already plumbed end to end.
- Conventions: **colon** calls on the render ctx (`c:text(...)` passes self),
  **dot** calls on modules (`ui.invalidate("gray")`, `sys.battery_percent()`
  do not).

### TrueType text (shipped)

`minios-gfx` embeds no font policy of its own; the host supplies a `FontSet`
(regular + bold). Text rendering is `ab_glyph` (pure Rust, `no_std` + `libm`):
TrueType outlines → per-pixel coverage → **alpha-blended into the gray8
canvas**, so glyph edges carry intermediate grays that the Bayer quantizer maps
to the panel's 4 levels. On the 235 ppi e-ink this reads as smooth, non-blocky
text — verified in the sim snapshots by checking for intermediate-gray edge
coverage. Assets: Fira Sans Regular/Bold (OFL) in `assets/fonts/`.

Lua surface:

- `c:text(x, y, str, color, size, style?)` — `size` is the **line height in
  pixels**, `y` is the top of the line box, `style` is `"regular"` or `"bold"`.
- `ui.text_width(str, size, style?)` and `ui.text_height(size)` — real font
  metrics, so apps and the kit can measure, wrap, center and clip.
- The bitmap `font8x8` remains for the kernel's panic-grade fallback card.

### Component kit (`apps/lib/kit.lua`, shipped)

Apps build UI from widgets instead of hand-placing text. Every widget has the
same contract: `:measure(width) -> height`, `:draw(c, x, y, width)`, and
`:hit(x, y) -> id|nil` — widgets remember their absolute rect at draw time, so
after a render the hit map is valid (the e-ink retained-image model). The kit
is itself a Lua chunk the host runs in each app's VM (global `kit`), built
entirely on the public `c:`/`ui.`/`sys.` API — proof that third-party apps can
build real UI.

Widgets: `label` (wraps, aligns), `button` (bordered, hit ids), `bar`
(progress), `rule`, `spacer`, `row` (fixed-width children + flex shares),
`column` (padding, gaps), `list` (rows with sub-labels, enabled/disabled),
`tabs` (equal-width tab bar, active tab inverted black, hit ids), and
`swipe_guard` (`:feed(phase, x, y) -> "left"|"right"|nil`, threshold-tuned)
for gesture navigation.

### System shell (`apps/shell`, shipped)

The simulator now boots a real shell instead of the placeholder card. Every
page is wrapped in shared chrome: a status bar (clock, battery) and a tab bar
with the active tab inverted. Home shows a large clock, battery bar and nav
buttons; apps lists real and not-yet-shipped entries; settings holds session
toggles — persistence lands with the M2 kv store; about shows live kernel
stats. UP/DOWN cycle pages, **swipes** change pages through `swipe_guard`,
taps hit kit widgets (tabs, rows, buttons), AI forces a grayscale repaint,
idle → sleep → wake returns home. The minimal `apps/launcher` remains as the
smallest-possible example app.

## 9. Lua app API (draft for M3)

Modules, each granted per the manifest's `uses` list:

| Module | Surface |
| --- | --- |
| `ui` | canvas ctx: `clear`, `text`, `line`, `rect`, `roundrect`, `circle`, `image`; `ui.invalidate("partial"/"full"/"gray")` |
| `sys` | `battery()`, `now()`, `wake_reason()`, `sleep_after(ms)`, `device()` |
| `input` | `on.touch(fn)`, `on.button(fn)`, gesture helpers |
| `net` | `scan()`, `join_saved()`, `get/get_json/post(...)` — yield-style async |
| `store` | namespaced `get/set/del` KV, `read(asset)` from own package |
| `timer` | `after(ms, fn)`, `every(ms, fn)` — merged into the OS wake scheduler |
| `sensors` | `env()` (SHT40), IMU orientation/tap events |
| `sound` | buzzer patterns |

Lifecycle: the OS calls `on.wake(reason)`, `on.event(e)`, `on.render(ctx)` and
enforces budgets per call. Blocking APIs (`net.get_json`) yield via coroutines
and look synchronous to the app — the classic Lua pattern, and the reason
coroutine support in the VM is non-negotiable.

Example app:

```lua
-- manifest.lua
return {
  id      = "studio.example.weather",
  name    = "Weather",
  version = "0.1.0",
  api     = 1,
  entry   = "main.lua",
  uses    = { "net.http", "rtc" },
  wake    = { every = 30 * 60 },
}

-- main.lua
local ui, sys = require("ui"), require("sys")
local weather = {}

function on.wake(reason)
  weather = sys.get_json("http://192.168.1.10/weather") or weather
  ui.invalidate("full")
  sys.sleep_after(30 * 60 * 1000)
end

function on.render(c)
  c:clear("white")
  c:text(24, 24, weather.place or "…", "black", 3)
  c:text(24, 80, (weather.temp_c or 0) .. " deg", "black", 6)
end
```

Sandbox rules: no `io`, `os`, `debug`; `require` limited to the blessed modules
and the app's own package; per-app storage namespace; per-call fuel and heap
caps; render deadline. An app that blows a budget is killed and an error card is
shown — the OS never hangs.

Implemented today (`apps/shell` runs on it): `on.render(c)` with `c:clear`,
`c:line`, `c:rect_fill`, `c:rect_stroke`, `c:circle_fill`, `c:circle_stroke`,
`c:text(x, y, str, color, size, style?)` (TrueType via `ab_glyph`);
`ui.invalidate("partial"/"full"/"gray")`, `ui.width()`, `ui.height()`,
`ui.text_width`, `ui.text_height`; `sys.battery_percent`,
`sys.battery_charging`, `sys.uptime_s`, `sys.sleep_in_s`, `sys.refreshes`,
`sys.partials_since_full`, `sys.last_mode`, `sys.last_refresh_ms`,
`sys.clock_s`; handlers `on.touch(x, y, phase)`, `on.button(name, down)`,
`on.wake(reason)`, `on.render(c)`; manifest fields `id`, `name`, `version`,
`entry`, `uses`. The component kit (`kit`) ships as a global library.
Roundrect, images, `net`, `store`, `timer`, `sensors` and `sound` land with
their milestones.

## 10. Packaging and distribution

A `.minapp` is a ZIP (stored or deflate — read via pure-Rust `miniz_oxide`):
`manifest.lua`, `main.lua`, `assets/*`, optional `icon.png`.

Phone-free sideloading paths, in order:

1. **microSD** (M5): drop `.minapp` files on a card; on boot the launcher scans
   `/apps`, shows an install screen with the permission list from the manifest,
   and installs into internal flash. The card reader shares SPI2 with the panel —
   the HAL owns the bus and arbitrates (SD traffic rides in panel BUSY windows).
2. **LAN upload** (M5+): while docked/charging on Wi-Fi, a tiny HTTP upload page
   served by the device. Still no phone required — any browser on the LAN works,
   and the device's own screen confirms the install.
3. **BLE provisioning** — optional, later.

Installed apps live in an **AppFS** partition of the 32 MB flash (simple
container format, written by us), plus a log-structured KV store for settings
and per-app state (our own wear-leveled implementation — small, self-contained).
FAT on microSD via pure-Rust `fatfs`/`embedded-sdmmc` stacks.

## 11. System apps

The launcher, settings, Wi-Fi setup (with the on-screen touch keyboard), clock
and notes are **Lua system apps on the same public API**, shipped in the image.
That is the dogfood proof that the API is flexible enough for real UI work.
Rust keeps only what must never fail: boot splash, panic/failure card, and the
kernel services themselves. (Today's `SplashApp` is the interim Rust card until
M3 stands the Lua runtime up.)

## 12. Roadmap

| Milestone | Scope | Acceptance |
| --- | --- | --- |
| **M0 — this scaffold** | Workspace, `hal`/`kernel`/`gfx`/`eink`/`script` seam, simulator (windowed + headless + regression test), firmware skeleton | `cargo run -p minios-sim -- --headless` produces 4 BMP snapshots; `cargo test` passes; interactive card works in windowed sim |
| **M1 — device bring-up** | espup toolchain; `esp-hal` init + PSRAM heap; SSD1677/SSD2677 probe + waveforms; GT911 touch; buttons; BQ27220; serial log | Splash card on real hardware; all three refresh modes; touch + buttons alive; battery % real |
| **M1 so far — host side done** | espup installed; xtensa build green (`esp-hal` 1.2 + esp-alloc PSRAM heap); full panel driver ported from Seeed's ESP-IDF C (`firmware/sticky/src/epd.rs`): both controllers, hardware probe via esp-hal half-duplex SPI, mono full/partial with plane sync, gray4 via DTM planes (1677) / native 2bpp stream (2677), temperature-bucketed OTP waveforms (2677); device `Hal` with buttons + clock; kernel + SplashApp boots on-device; standby on idle | ✅ firmware builds; flash blocked only on serial port permissions |
| **M2 — OS core** | Light/deep sleep with wake rehydration; RTC alarms; KV store in flash; dirty-rect partials; ghost-recovery tuning; microSD mount | Survives unplug/replug cycle; scheduled wake redraws clock card; measured battery life in sim model matches rough device estimate |
| **M3 — scripting** | Vendored piccolo (no_std patch set); `ScriptVm` backend; budgets; port splash + launcher + settings to Lua | Lua app renders on device; a runaway Lua app is killed without harming the OS |
| **M3-early — done** | Host backend on crates.io piccolo 0.3.3: `LuaApp`, sandboxed stdlib, draw-command budget, error card, `apps/launcher` Lua system app, Lua end-to-end sim regression | ✅ the simulator boots a Lua launcher; kill/budget paths tested |
| **Shell & kit — done** | TrueType rendering (ab_glyph, alpha-blended, dithered), `apps/lib/kit.lua` component kit, `apps/shell` system shell with home/apps/settings/about | ✅ shell pipeline regression; AA edge coverage verified in snapshots |
| **OS core on host — done** | Dirty-rect partial refreshes (diff planes, 60 % window rule, no-op skip), `Hal::clock_s` seam for the RTC, sim battery-drain model with per-run mAh reporting, shell tabs + swipe navigation | ✅ kernel refresh-policy unit tests; battery drain asserted in pipelines; ghost fade math verified in snapshots |
| **M4 — networking** | `esp-radio` STA; Wi-Fi setup app with touch keyboard; HTTP client (+TLS decision); weather sample app; LAN wake jobs | Device joins WPA2 network entirely from its screen; scheduled fetch + sleep works end to end |
| **M5 — packaging/store** | `.minapp` zip; AppFS; microSD install flow + permission screens; LAN upload; OTA self-update (signed) | Install/uninstall entirely on-device; OS self-update rollback works |
| **M6 — polish** | Buzzer + PDM mic APIs, IMU gestures, BLE, battery-saver mode, ULP wake experiments, gallery-quality system apps | — |

## 13. Risk register

| Risk | Severity | Mitigation |
| --- | --- | --- |
| Panel waveform/LUT port (two controller variants) | High (M1 blocker) | Port LUT tables from Seeed's ESP-IDF examples; auto-probe like their firmware; test matrix both panels |
| piccolo `no_std` patches unmerged | Medium | Vendored fork in `third_party/`; both #113 and #136 exist as working patch sets; same fork on host sim |
| esp-radio memory pressure (internal SRAM) | Medium | Budget internal SRAM for radio first; Lua heap + canvas live in PSRAM (8 MB is roomy); measure in M4 |
| Shared SPI2 (SD vs panel) | Medium | HAL owns the bus; SD reads scheduled into panel BUSY waits; M2 |
| GT911 quirks (address strap, reset sequencing) | Low | Known-good init from Seeed examples; verify on unit |
| HTTPS for real-world APIs | Medium | `embedded-tls` (pure Rust, TLS 1.3) in M4; plain HTTP for LAN first |
| Untrusted app DoS | Low (by design) | piccolo fuel + heap caps; render deadlines; kill-not-hang |

## 14. Repository layout and commands

```
crates/
  minios-gfx/      gray8 canvas, shapes, TrueType text, 4-level dither (no_std)
  minios-eink/     refresh modes, panel policy constants (no_std)
  minios-hal/      the Hal seam + event/battery types (no_std)
  minios-kernel/   event loop, refresh policy, power FSM, App trait, SplashApp
  minios-script/   VM seam: ScriptVm, Manifest, Budget; `piccolo` feature hosts
                   LuaApp, the kernel::App adapter and the error card
  minios-sim/      host virtual device (windowed + headless + tests)
apps/
  lib/kit.lua      component kit: label, button, bar, rule, spacer, row,
                   column, list — measure / draw / hit
  shell/           the system shell (home, apps, settings, about)
  launcher/        the minimal example app
assets/fonts/      Fira Sans Regular/Bold (OFL)
firmware/sticky/   esp-hal binary crate, own workspace (xtensa, M1)
docs/DESIGN.md     this document
```

```sh
cargo run -p minios-sim                       # windowed virtual device
cargo run -p minios-sim -- --headless         # scripted run, BMP snapshots
cargo test --workspace                        # includes the sim regression

# device (espup + espflash installed; espup install already done on this host):
cd firmware/sticky
. $HOME/export-esp.sh                         # xtensa gcc on PATH
cargo build
espflash flash --port /dev/ttyACM0 target/xtensa-esp32s3-none-elf/debug/sticky-firmware
espflash monitor /dev/ttyACM0                # serial log
```

Window dependencies (winit/softbuffer) are behind the default `window` feature;
build with `--no-default-features` on headless CI hosts.
