# Minios

A small operating system for the [Seeed Studio reTerminal Sticky](https://www.seeedstudio.com/reTerminal-Sticky-p-6861.html):
an ESP32-S3 with an 800×480 touch e-ink display. Rust core from the reset vector,
**Lua apps** (pure-Rust piccolo VM), managed entirely from the device's own screen.

Read the design first: [`docs/DESIGN.md`](docs/DESIGN.md).

```sh
cargo run -p minios-sim                    # windowed virtual device, boots the Lua shell
cargo run -p minios-sim -- --headless      # scripted shell run + BMP snapshots
cargo test --workspace                     # end-to-end sim regressions (Rust + Lua + shell)
```

The **system shell** (`apps/shell`) is a Lua app built on the component kit
(`apps/lib/kit.lua` — labels, buttons, rows, lists, bars with measure/draw/hit),
the same way third-party apps will be built. Text renders from TrueType
(Fira Sans via pure-Rust `ab_glyph`), alpha-blended into the grayscale canvas so
edges dither smoothly on the 4-level e-ink panel.

The minimal `apps/launcher` shows the smallest possible app (~40 lines of Lua).
Everything an app can do — including misbehave — is sandboxed: exceed your
draw budget or throw, and the OS kills you and shows an error card.

In the simulator window: click the panel to touch (taps hit kit widgets,
**drag across the panel to swipe pages**), click the UP/AI/DOWN rail buttons,
arrows/space for buttons, `1`–`0` sets battery, `c` toggles charging, `t`
advances the clock an hour, `s` saves a snapshot, `q` quits. The battery
drains with use — every panel refresh visibly costs power, exactly like the
real device.

The device firmware lives in `firmware/sticky` (own Cargo workspace, xtensa
target). Bring-up is milestone M1 in the roadmap; the host-side simulator is
the primary development loop until then.
