# FlyStation

[![CI](https://github.com/RockMonk/flystation/actions/workflows/ci.yml/badge.svg)](https://github.com/RockMonk/flystation/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](./LICENSE)

A native gamepad remapper and device-configuration tool for **Flydigi**
controllers — an open alternative to **Flydigi Space Station + reWASD**.
Written in **Rust**, GUI on **iced**, running on **Linux and Windows**.

**[Русская версия / Russian version](./README.ru.md)**

> ## ⚠️ Early alpha — v0.3.5-alpha
> This is an **early alpha** release. The core is covered by **600+ automated tests**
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
- **Profiles**: hot-swap, 4 slots with hotkeys, Shift layers, shortcuts;
  auto-select / auto-create (`<device>-basic`) / auto-switch per device kind;
  a profile applies only to its own device kind.
- **Multiple gamepads**: the daemon sees all connected pads; with more than one,
  an active-pad switcher appears in the top bar (Auto or a specific pad). The
  active output is always a single pad; switching picks a profile by device type.
- **Combos/macros** with pauses, rumble and loops; **recording macros from the pad**.
- **Rumble patterns**: record strength/duration/pause steps, loop them, and bind a
  pattern on top of any button mapping (e.g. trigger → left-click + weapon recoil)
  **or to an analog zone** (plays on zone entry, stops on exit — works on Vader 2
  analog triggers with no digital edge); global library shared across profiles,
  while-held/toggle modes, live preview.
- **Radial menus**: 2–8 sectors, opened by holding a button, sector picked with the
  right stick, action fired on release; live wheel overlay in the GUI.
- **Analog**: deadzones (inner + outer), response curves, stick/trigger zones
  (with hysteresis), dt-based stick filtering (jitter↔smooth).
- **Gyro → mouse/stick**, flick stick, virtual gyro, stick → mouse, mouse → stick.
  For the stick target: left/right stick choice, merge mode (replace or add
  on top of the physical stick), dt-based micro-motion filter (jitter↔smooth),
  deflection deadzone, response curve, game-channel compensation (the game's own
  deadzone/curve) and **small-movement precision** (0–1, full-range: soft-knee
  input gate + micro-gain of fine deflections).
- **Output standard per profile**: `output_device = xinput / switch-pro / native`.
  The input transport is a property of the source device (DInput/XInput/Switch —
  the pad's own hardware mode); the output is the profile's choice. In `native`
  ("Прямой"/direct) there is no virtual pad — games see the physical controller in
  its original standard, and the profile only adds keyboard/mouse: pad→pad
  mappings and stick processing do not take effect there (the UI warns and
  counts them on Apply). The output chips edit the draft; the daemon switches
  on Apply, and the applied standard is shown next to them ("в игре: …") from
  the daemon status.
- **Device config**: LED steady/streamlined, stick curves, backup/restore,
  **auto-sleep timer** (Vader 4 Pro: 0–30 min slider on the Settings page,
  0 = never; official presets 60/180 also accepted; DInput command 242;
  live-verified all 0..30 values by read-back plus real sleep/wake 2026-12-26) —
  writes only through the safety model (backup, intent journal, read-back,
  verified rollback, crash recovery).
- **GUI**: dark theme and high-contrast light theme, full Russian/English
  localization, capability-driven sections per device, vector pad diagrams with
  live highlighting, resizable sidebar, undo/redo draft with **independent Save /
  Apply / Discard** (apply without saving, save without applying), command palette
  (Ctrl+K), input tester with CSV export, status-bar notifications with actions,
  and single-instance launch (a second launch focuses the existing window).
- FF-passthrough with watchdog, hotplug/reconnect, latency metrics.

## Device support — honest status

### ✅ Verified on real hardware

| Device / mode | What was tested |
|---|---|
| **Flydigi Vader 4 Pro** (2.4G dongle, DInput, V1 protocol `04b4:2412`) | All buttons incl. M1–M4/C/Z, sticks, triggers, gyro, D-pad; remapping, profiles, Shift layers, combos, zones, radial menu, gyro→mouse; gyro→stick incl. small-movement precision (live-checked 2026-12-21); rumble patterns live; active-pad switcher with a second pad (Vader 2); LED & stick-curve writes, config backup/restore (LED persists across pad power-off — full 840 B config 84/84 → 500 ms → full 500 B LED 50/50; owner-confirmed on hardware including daemon write + power-cycle 2026-12-24; **auto-sleep timer** 0–30 min (0 = never; slider on the Settings page; all values 0..30 confirmed by read-back, official presets 60/180 too) via DInput command 242 with backup/journal/read-back/rollback and live-verified real sleep+wake/persistence 2026-12-26; macro recording. Gyro axis signs in V1 DInput fixed to the V2/Switch Pro convention (2026-12-21; owner-confirmed 2026-12-22). |
| **Vader 4 Pro in XInput mode** (dongle `045e:028e`, evdev/xpad) | Connection, buttons/sticks, Xbox layout, profile separation, rumble |
| **Vader 4 Pro in Switch Pro mode over Bluetooth** (`057e:2009`) | Buttons, D-pad, sticks, HD rumble, IMU gyro→mouse (axis mapping confirmed), no double input |
| **Flydigi Vader 2 / Vader 2 Pro** (`04b4:2412`, DeviceType 20/21/22/23) | Model detection via `0xEC` info response, packed 12-bit gyro parsing (gyro live-verified 2026-12-21), **LED writes** (steady = mode 0, owner-confirmed 2026-12-23; streamlined live-verified 2026-12-21, speed range remapped slower; the reader tops up lost 2.4G packets so a write can take ~10–20 s; LED applies until pad power-off — flash persistence in progress); full config writes enabled (the write path is hardware-verified by the LED patch); **rumble** — strength + duration adjustable and sustained, overall level adjustable (hardware-verified 2026-12-15/21: V1 motors auto-stop, so the daemon refreshes the `0x0F` command every 50 ms while active); rumble patterns live; active-pad switcher with a second pad (V4P) |
| **Flydigi Vader 4 Pro on Windows 11** (2.4G dongle & USB: DInput, XInput, Switch Pro incl. Bluetooth) | Windows port W0–W7 hardware-verified (2026-12-17/18): discovery/info, virtual Xbox 360 pad (ViGEmBus), end-to-end remap, Key/MouseButton, gyro→mouse, GUIDE bit, profile slots, 4-channel rumble + game FF, HidHide physical-pad hiding, WM_DEVICECHANGE hotplug (~120 ms reconnect), XInput session (XInputGetStateEx, ~420 Hz), Switch Pro session (init/calibration/IMU), installer; UI without a console window |

### 🧪 Experimental — implemented, NOT hardware-verified

| Device / mode | Notes |
|---|---|
| **Flydigi Apex 4** (DeviceType 84), **Vader 3 Pro** (80/81) | Same V1 protocol, per-model parsing; **writes disabled** (read-only) until a tester confirms |
| **Sony DualShock 4 / DualSense / DualSense Edge** (`054c:05c4/09cc/0ba0/0ce6/0df2`) | Via kernel `hid-playstation` (evdev + motion sensors), Edge paddles → M1–M4. **No hardware tester yet.** Touchpad, lightbar, battery and adaptive triggers are not supported |
| **Switch Pro Controller over USB** | Bluetooth path verified; USB handshake implemented but not live-tested |
| **Vader 2 at 125/250/500 Hz polling** | Throttled-read fixes are unit-tested; live check pending |
| **Native output mode in SDL/Steam games** | Visibility switching (udev unbind + root helper) implemented and unit-tested; live in-game check pending |

### ❌ Not implemented yet

- Per-app auto-profiles; system tray icon with right-click Exit and close-to-tray (live check pending — see `docs/NEXT_STEPS.md`).
- Windows: Sony *input* sessions are Linux-only; on Windows the Flydigi V1 family,
  XInput pads and Switch Pro controllers are read. Config/LED writes on Windows stay
  disabled until verified. An XInput pad cannot be hidden by HidHide (double input in
  xinput→xinput). Code signing (the alpha binaries are unsigned → SmartScreen warning).
- Virtual DS4 output; Sony touchpad/lightbar/battery/adaptive triggers.
- PKGBUILD/AUR package (AppImage on Linux, Inno Setup installer + portable ZIP on Windows).

## Download & run (AppImage, early alpha)

Grab `FlyStation-0.3.5-alpha-x86_64.AppImage` from
[Releases](https://github.com/RockMonk/flystation/releases):

```bash
chmod +x FlyStation-0.3.5-alpha-x86_64.AppImage
./FlyStation-0.3.5-alpha-x86_64.AppImage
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

## Download & run (Windows 11 x64, early alpha)

Grab `FlyStation-Setup-x64.exe` (installer) or `FlyStation-windows-x64.zip` (portable)
from [Releases](https://github.com/RockMonk/flystation/releases).

- **Installer** (Inno Setup): installs to `%ProgramFiles%\FlyStation`, Start-menu shortcut,
  optional autostart, uninstaller. It bundles `ViGEmClient.dll` and installs the
  **ViGEmBus** driver (required for the virtual pad) and **HidHide** (optional, physical-pad
  hiding) only when the matching service is absent.
- **Portable ZIP**: `flystationd.exe` / `flystation-ui.exe` / `flystation-cli.exe` +
  `ViGEmClient.dll` + profiles + README. Put `ViGEmClient.dll` next to `flystationd.exe`.

Requirements: Windows 11 x64; the Flydigi pad in **DInput mode** (2.4G dongle `04b4:2412`
or USB), **XInput mode** or **Switch mode** (all three are read by the daemon). The virtual
Xbox 360 pad needs the **ViGEmBus** driver; hiding the physical pad from games needs
**HidHide** (HID modes only — XInput pads cannot be hidden). The GUI auto-starts the daemon.

```powershell
flystation-ui.exe                 # GUI (launches the daemon)
flystation-cli.exe info           # device info
flystation-cli.exe status         # daemon status
```

Build the packages from source: `packaging\windows\package.ps1` (portable ZIP) and
`packaging\windows\build-installer.ps1` (Inno Setup installer; needs Inno Setup 6).
Full setup/run/live-test details: [`docs/WINDOWS.en.md`](./docs/WINDOWS.en.md).

> The Windows binaries are **unsigned** (early alpha) — Windows SmartScreen may warn.
> Config/LED writes are disabled on Windows until hardware-verified.

## Build from source

Linux build deps: `libudev`, `libxkbcommon`, `wayland`, `pkg-config`
(for hidapi and iced/wgpu). On Arch/CachyOS these are usually present.
Rust toolchain is pinned in `rust-toolchain.toml` (1.98.1).

```bash
cargo build --workspace
cargo test --workspace            # 600+ tests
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
| `platform` | PAL: Linux (evdev/uinput/uhid/udev) / Windows (hidapi, ViGEmBus, SendInput, HidHide, WM_DEVICECHANGE) |
| `flystationd` | daemon + tracing logging; Linux and Windows |
| `flystation-ipc` | daemon IPC protocol (Unix socket / Windows named pipe, NDJSON; limits, peercred/SID, deadlines) |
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
- [`docs/LAYERS.en.md`](./docs/LAYERS.en.md) — Shift layers guide (semantics, UI, FAQ)
- [`docs/TROUBLESHOOTING.en.md`](./docs/TROUBLESHOOTING.en.md) — double input, native mode, permissions
- [`docs/DEVICE_SUPPORT_RESEARCH.en.md`](./docs/DEVICE_SUPPORT_RESEARCH.en.md) — protocol & device research
- [`docs/PROTOCOL-V4P.en.md`](./docs/PROTOCOL-V4P.en.md) — Vader 4 Pro protocol notes
- [`docs/UI_CONCEPT.en.md`](./docs/UI_CONCEPT.en.md), [`docs/UI_REDESIGN_MAP.en.md`](./docs/UI_REDESIGN_MAP.en.md) — GUI design
- [`docs/RUMBLE_PATTERNS_PLAN.en.md`](./docs/RUMBLE_PATTERNS_PLAN.en.md) — rumble patterns design
- [`docs/NEXT_STEPS.en.md`](./docs/NEXT_STEPS.en.md) — next steps & Windows port feasibility
- [`docs/WINDOWS.en.md`](./docs/WINDOWS.en.md) — Windows port (W0–W7): setup, run, live-test checklist
- [`RESEARCH.en.md`](./RESEARCH.en.md), [`PLAN.en.md`](./PLAN.en.md) — research & roadmap
- [`AUDIT-2026-12-10.en.md`](./AUDIT-2026-12-10.en.md), [`AUDIT-2026-12-13.en.md`](./AUDIT-2026-12-13.en.md) — full audits
- [`FIXES.txt`](./FIXES.txt) — changelog of every fix (Russian)

Russian originals: [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md),
[`docs/PROFILES.md`](./docs/PROFILES.md), [`PLAN.md`](./PLAN.md), etc.

## Third-party components

FlyStation builds on these open-source projects (Windows port):

| Component | Version / pin | License | Role |
|---|---|---|---|
| [ViGEmBus](https://github.com/nefarius/ViGEmBus) | 1.22.0 | BSD-3-Clause | Virtual Xbox 360 pad driver (kernel) |
| [ViGEmClient](https://github.com/nefarius/ViGEmClient) | master `b66d02d` | MIT | User-mode client DLL (built from source, shipped next to the daemon) |
| [HidHide](https://github.com/nefarius/HidHide) | 1.5.230 | MIT | Hides the physical pad from games in virtual modes |
| [Inno Setup](https://jrsoftware.org/isinfo.php) | 6 | jrsoftware license | Windows installer compiler |
| [iced](https://github.com/iced-rs/iced) / [wgpu](https://github.com/gfx-rs/wgpu) | — | MIT / Apache-2.0 | GUI toolkit + GPU rendering |

The ViGEm project is archived/EOL (Sept 2023) but the drivers work on Windows 11.
Driver installers are redistributed unmodified from the official releases; their licenses
ship alongside. FlyStation itself is MIT.

## License

**MIT** — see [`LICENSE`](./LICENSE). Relicensed from GPL-3.0-or-later on
2026-12-13 to be maximally permissive for modification and reuse.
