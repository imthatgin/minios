# Minios

A small operating system for the [Seeed Studio reTerminal Sticky](https://www.seeedstudio.com/reTerminal-Sticky-p-6861.html):
an ESP32-S3 with an 800×480 touch e-ink display. Rust core from the reset vector,
**Lua apps** (pure-Rust piccolo VM), managed entirely from the device's own screen.

Read the design first: [`docs/DESIGN.md`](docs/DESIGN.md).

```sh
cargo run -p minios-sim                    # windowed virtual device, boots the Lua launcher
cargo run -p minios-sim -- --headless      # scripted run + BMP snapshots
cargo test --workspace                     # end-to-end sim regressions (Rust + Lua apps)
```

The launcher itself is a Lua system app — see `apps/launcher/main.lua`. It draws
with the same API third-party apps will use (`on.render(c)`, `ui.invalidate`,
`sys.*`), sandboxed with a draw-command budget: if an app misbehaves, it dies
and the OS shows an error card.

In the simulator window: click the panel to touch, click the UP/AI/DOWN rail
buttons, arrows/space for buttons, `1`–`0` sets battery, `c` toggles charging,
`s` saves a snapshot, `q` quits.

The device firmware lives in `firmware/sticky` (own Cargo workspace, xtensa
target). Bring-up is milestone M1 in the roadmap; the host-side simulator is
the primary development loop until then.
