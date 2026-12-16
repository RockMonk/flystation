# FlyStation

[![CI](https://github.com/RockMonk/flystation/actions/workflows/ci.yml/badge.svg)](https://github.com/RockMonk/flystation/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](./LICENSE)

A native **Linux** gamepad remapper and device-configuration tool for **Flydigi**
controllers — an open alternative to **Flydigi Space Station + reWASD**.
Written in **Rust**, GUI on **iced**, designed with a future Windows port in mind.

**[Русская версия / Russian version](./README.ru.md)**

> ## ⚠️ Early alpha — v0.1.1-alpha
> This is an **early alpha** release. The core is covered by **439 automated tests**
> (unit, property-based, fuzzing, mock-IPC integration) and runs on real hardware,
> but only some device paths have been hardware-verified (see the honest status
> table below). Expect rough edges. Device-config writes always follow a
> **backup → write → read-back → rollback** safety model, but you use this software
> at your own risk.

> ## 🤖 AI-assisted development
> This project was developed with **substantial AI assistance** (the Qwen Code CLI
> agent) under human direction: the owner defines requirements, reviews every
> change and performs **all hardware testing**. Most of the code, tests and
> documentation were AI-generated.

## What it does

A daemon reads the physical gamepad (hidraw / evdev), applies a **TOML mapping
profile** in a pure, deterministic input engine, and emits the result through
virtual devices: an **Xbox 360 pad** (uinput), a **Switch Pro Controller** (uhid),
and **keyboard + mouse**. The device itself can also be configured (LED, stick
curves, config backup/restore) over the Flydigi protocol. A GUI (iced) and a CLI
talk to the daemon over a Unix-socket JSON IPC.

- **Remapping**: button → button / key / mouse, activators
  (single/double/triple/long/start/release), turbo, toggle, swap, mute.
- **Profiles**: hot-swap, 4 slots with hotkeys, Shift layers, shortcuts; a profile
  applies only to its own device kind.
- **Combos/macros** with pauses, rumble and loops; **recording macros from the pad**.
- **Rumble patterns**: record strength/duration/pause steps, loop them, and bind a
  pattern on top of any button mapping (e.g. trigger → left-click + weapon recoil);
  global library shared across profiles, while-held/toggle modes, live preview.
- **Radial menus**: 2–8 sectors, opened by holding a button, sector picked with the
  right stick, action fired on release; live wheel overlay in the GUI.
- **Analog**: deadzones, response curves, stick/trigger zones (with hysteresis).
- **Gyro → mouse/stick**, flick stick, virtual gyro, stick → mouse, mouse → stick.
- **Output standard per profile**: `output_device = xinput / switch-pro / native`.
  In `native` mode there is no virtual pad — games see the physical controller in
  its original standard, and the profile only adds keyboard/mouse.
- **Device config**: LED steady/streamlined, stick curves, backup/restore —
  writes only through the safety model (backup, intent journal, read-back,
  verified rollback, crash recovery).
- **GUI**: dark "hardware" theme, capability-driven sections per device, vector pad
  diagrams with live highlighting, undo/redo draft with explicit "Apply", command
  palette (Ctrl+K), input tester with CSV export, toasts with actions.
- FF-passthrough with watchdog, hotplug/reconnect, latency metrics.

## Device support — honest status

### ✅ Verified on real hardware

| Device / mode | What was tested |
|---|---|
| **Flydigi Vader 4 Pro** (2.4G dongle, DInput, V1 protocol `04b4:2412`) | All buttons incl. M1–M4/C/Z, sticks, triggers, gyro, D-pad; remapping, profiles, Shift layers, combos, zones, radial menu, gyro→mouse; LED & stick-curve writes, config backup/restore; macro recording |
| **Vader 4 Pro in XInput mode** (dongle `045e:028e`, evdev/xpad) | Connection, buttons/sticks, Xbox layout, profile separation, rumble |
| **Vader 4 Pro in Switch Pro mode over Bluetooth** (`057e:2009`) | Buttons, D-pad, sticks, HD rumble, IMU gyro→mouse (axis mapping confirmed), no double input |
| **Flydigi Vader 2 / Vader 2 Pro** (`04b4:2412`, DeviceType 20/21/22/23) | Model detection via `0xEC` info response, packed 12-bit gyro parsing, **LED writes** (steady colors + off, hardware-verified); full config writes enabled (the write path is hardware-verified by the LED patch); **rumble** — strength + duration adjustable and sustained (hardware-verified 2026-12-15: V1 motors auto-stop, so the daemon refreshes the `0x0F` command every 50 ms while active) |

### 🧪 Experimental — implemented, NOT hardware-verified

| Device / mode | Notes |
|---|---|
| **Flydigi Apex 4** (DeviceType 84), **Vader 3 Pro** (80/81) | Same V1 protocol, per-model parsing; **writes disabled** (read-only) until a tester confirms |
| **Sony DualShock 4 / DualSense / DualSense Edge** (`054c:05c4/09cc/0ba0/0ce6/0df2`) | Via kernel `hid-playstation` (evdev + motion sensors), Edge paddles → M1–M4. **No hardware tester yet.** Touchpad, lightbar, battery and adaptive triggers are not supported |
| **Switch Pro Controller over USB** | Bluetooth path verified; USB handshake implemented but not live-tested |
| **Vader 2 at 125/250/500 Hz polling** | Throttled-read fixes are unit-tested; live check pending |
| **Native output mode in SDL/Steam games** | Visibility switching (udev unbind + root helper) implemented and unit-tested; live in-game check pending |

### ❌ Not implemented yet

- Per-app auto-profiles and tray icon (phase 6b).
- Windows port (phase 9) — the PAL layer is a stub with explicit errors; the
  workspace builds on Windows but the daemon does not run there.
- Virtual DS4 output; Sony touchpad/lightbar/battery/adaptive triggers.
- PKGBUILD/AUR package (AppImage is the current distribution format).

## Download & run (AppImage, early alpha)

Grab `FlyStation-0.1.1-alpha-x86_64.AppImage` from
[Releases](https://github.com/RockMonk/flystation/releases):

```bash
chmod +x FlyStation-0.1.1-alpha-x86_64.AppImage
./FlyStation-0.1.1-alpha-x86_64.AppImage
```

The AppImage bundles the GUI, the daemon and the CLI; the GUI auto-starts the
daemon. It needs a desktop session (X11/Wayland client libraries are loaded from
the host). **System integration is not installed by the AppImage** — for full
functionality install the contrib files once (see below). Reproducible build:
`packaging/build-appimage.sh`.

### System integration (recommended)

```bash
# Hide the physical Flydigi game interface in virtual modes (udev unbind of iface 0):
sudo install -m644 contrib/udev/70-flystation.rules /etc/udev/rules.d/
# Root helper for native mode (bind/unbind via sudo -n, group %flystation):
sudo install -m755 contrib/helper/flystation-hid-switch /usr/local/bin/
sudo install -m640 contrib/sudoers.d/flystation-hid /etc/sudoers.d/
# SDL environment (Switch Pro ignore + Flydigi vendor-iface guard):
install -Dm644 contrib/environment.d/flystation.conf ~/.config/environment.d/flystation.conf
sudo udevadm control --reload && sudo udevadm trigger
```

Without the udev rule the physical pad stays visible to games in virtual modes
(double input). Without the helper, `native` mode cannot return the game interface
to the system (keyboard/mouse still work). Re-login after installing environment.d.
Details and troubleshooting: [`docs/TROUBLESHOOTING.md`](./docs/TROUBLESHOOTING.md).

## Build from source

Linux build deps: `libudev`, `libxkbcommon`, `wayland`, `pkg-config`
(for hidapi and iced/wgpu). On Arch/CachyOS these are usually present.
Rust toolchain is pinned in `rust-toolchain.toml` (1.98.1).

```bash
cargo build --workspace
cargo test --workspace            # 439 tests
cargo clippy --workspace --all-targets -- -D warnings

cargo run -p flystationd          # daemon
cargo run -p flystation-cli -- info
cargo run -p flystation-ui        # GUI (FLYSTATION_UI_MOCK=1 for a mock backend)
```

Logging: `tracing` to stderr + daily-rotated files in `~/.local/state/flystation/logs`
(14 newest kept). Control with `RUST_LOG`, e.g.
`RUST_LOG=flydigi_proto=trace,input_engine=debug cargo run -p flystationd`.

## Architecture

Cargo workspace; the core is OS-independent, everything OS-specific lives behind
a PAL (`platform`). Full description: [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md).

| Crate | Role |
|---|---|
| `flydigi-proto` | V1/Switch/XInput/Sony protocols, discovery (hidapi), `DeviceState` |
| `input-engine` | pure deterministic mapping engine (injectable clock, zero-alloc hot path) |
| `vdev` | virtual device models / key codes |
| `platform` | PAL: Linux (evdev/uinput/uhid/udev) / Windows stub (phase 9) |
| `flystationd` | daemon + tracing logging; standalone on Linux only |
| `flystation-ipc` | daemon IPC protocol (Unix socket, NDJSON; limits, peercred, deadlines) |
| `flystation-cli` | CLI (clap) |
| `flystation-ui` | GUI (iced), capability-driven, `DeviceBackend` adapter with mock |

Tests: parser fixtures, engine on a `VirtualClock`, proptest property tests,
parser fuzzing, mock-I/O device-config cycles, uinput loopback, mock-socket IPC
and CLI exit-code tests. CI: GitHub Actions matrix **ubuntu + windows**
(fmt/clippy/test) plus `cargo audit` and `cargo deny`.

## Documentation

English versions are available for every document (`.en.md` alongside the Russian
originals); the README itself is English-first with a [Russian version](./README.ru.md).

- [`docs/ARCHITECTURE.en.md`](./docs/ARCHITECTURE.en.md) — how it works, module by module
- [`docs/PROFILES.en.md`](./docs/PROFILES.en.md) — TOML profile reference
- [`docs/TROUBLESHOOTING.en.md`](./docs/TROUBLESHOOTING.en.md) — double input, native mode, permissions
- [`docs/DEVICE_SUPPORT_RESEARCH.en.md`](./docs/DEVICE_SUPPORT_RESEARCH.en.md) — protocol & device research
- [`docs/PROTOCOL-V4P.en.md`](./docs/PROTOCOL-V4P.en.md) — Vader 4 Pro protocol notes
- [`docs/UI_CONCEPT.en.md`](./docs/UI_CONCEPT.en.md), [`docs/UI_REDESIGN_MAP.en.md`](./docs/UI_REDESIGN_MAP.en.md) — GUI design
- [`docs/RUMBLE_PATTERNS_PLAN.en.md`](./docs/RUMBLE_PATTERNS_PLAN.en.md) — rumble patterns design
- [`docs/NEXT_STEPS.en.md`](./docs/NEXT_STEPS.en.md) — next steps & Windows port feasibility
- [`docs/WINDOWS.en.md`](./docs/WINDOWS.en.md) — Windows port (W0–W2): setup, run, live-test checklist
- [`RESEARCH.en.md`](./RESEARCH.en.md), [`PLAN.en.md`](./PLAN.en.md) — research & roadmap
- [`AUDIT-2026-12-10.en.md`](./AUDIT-2026-12-10.en.md), [`AUDIT-2026-12-13.en.md`](./AUDIT-2026-12-13.en.md) — full audits
- [`FIXES.txt`](./FIXES.txt) — changelog of every fix (Russian)

Russian originals: [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md),
[`docs/PROFILES.md`](./docs/PROFILES.md), [`PLAN.md`](./PLAN.md), etc.

## License

**MIT** — see [`LICENSE`](./LICENSE). Relicensed from GPL-3.0-or-later on
2026-12-13 to be maximally permissive for modification and reuse.
