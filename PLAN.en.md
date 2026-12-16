> English translation of [PLAN.md](./PLAN.md).

# Implementation Plan: FlyStation (working title)

A Rust-based alternative to Flydigi Space Station + reWASD for Linux, **designed with a
future Windows port in mind**. Target system: CachyOS (Arch). First and primary gamepad:
**Flydigi Vader 4 Pro**; the architecture is extensible to other devices.
Foundation: [`RESEARCH.md`](./RESEARCH.md).

**Locked-in decisions (2026-12-01):**
- Language: **Rust**. UI: **iced** (user's choice).
- Cross-platform: Linux-first, with the Windows port baked into the architecture (PAL).
- Gamepad extensibility: separate protocol modules + a shared `DeviceState` + declarative descriptions.
- Tests for all critical parts + extensive logging (tracing) — from the first phase.
- License: **MIT** (since 2026-12-13, stage D — the most open to modification; previously GPL-3.0-or-later), file `LICENSE`.

**Current status (2026-12-13, stage D):** phases 0–6 and 4b are complete and verified on hardware; the 2026-12-13 audit — stages A–C closed (418 tests). Stage D: relicensed to MIT, published on GitHub (RockMonk/flystation), bilingual README (EN/RU) with AI-assisted labeling and honest verification statuses, early-alpha AppImage v0.1.0-alpha. PKGBUILD/AUR remains deferred (AppImage is the current distribution format). Phase 4b is complete: the radial menu is configured in the profile, opened by holding a button, the sector is selected with the right stick and fires on button release. Switch Pro Controller support is implemented: the 0x30 hidraw protocol, USB handshake with skip on Bluetooth, stick calibrations from SPI, IMU, HD rumble, player LED, the switch-pro profile type, and hiding the physical evdev device. Cross-standard output: the profile's output_device (xinput / switch-pro) recreates the virtual pad — uinput Xbox 360 or uhid Switch Pro with 0x30 reports, subcommands and HD rumble; GyroToggle/GyroOn/GyroOff actions were added.
Working: passthrough, virtual pad, remapping, profiles with hot-swapping, activators,
Shift layers, slots, combos, zones, gyro→mouse/stick, flick stick, stick→mouse,
mouse→stick, device configuration (LED, stick curves, backup/restore) and the iced GUI
(profiles, mapping, sticks/triggers, gyro, lighting, combos, settings).
The 2026-12-04 audit (P1–P3) is complete; the 2026-12-06 audit: stages 1 (P0) and 2 (P1) closed,
stage 3 (P2 and documentation) in progress. Automated checks: 262 tests,
clippy -D warnings clean (details in FIXES.txt).
**UI 2.0 (phase 6c)**: concept approved (docs/UI_CONCEPT.md), stages 6c.1–6c.3
complete + partially 6c.4/6c.5 — 5 sections instead of 8 tabs, a mapping workspace
(vector pad + contextual inspector with progressive disclosure), a sage
theme, explicit "Apply", an LED editor with swatches.
Next in 6c: LED preview on the drawing, profile presets, onboarding, polish.
Then phase 7 (packaging and the Linux v0.1 release — with the new UI from the start); Switch Pro as
a physical device is implemented (2026-12-09), DS4/DualSense — phase **8a**
(generic drivers + SVG drawings), other
Flydigi — phase 8; virtual DS4/Switch/DualSense via uhid — a separate core task
(output selector in the UI). The Windows backend is still a stub with explicit errors,
IPC — Unix sockets; named pipes and ViGEm — phase 9.
Radial menu (4b) complete; per-app profiles and tray — in 6b.

---

## 1. Vision and scope

**What we are building:** a daemon + CLI + GUI (iced) that:
1. read the Vader 4 Pro fully (all buttons incl. M1–M4/C/Z, sticks, triggers, gyro, accel);
2. create virtual devices (Xbox/DS4/Switch-type gamepad, keyboard, mouse) and
   map input via profiles with reWASD-level capabilities (activators, Shift layers, combos, zones, curves, gyro-aim);
3. configure the device itself (curves/deadzone, LED, rumble, macros, triggers) —
   parity with Space Station;
4. run without root (udev rules), as a systemd user service; on Windows — via
   ViGEmBus/HidHide (Phase 9).

**What is NOT in the MVP:** mobile app, grouping of 4 devices, console
bridging, analog keyboards, crosshair overlay, other gamepads (Phase 8), Windows port (Phase 9).

**Principles:**
- **Cross-platform by design:** the core (`flydigi-proto`, `input-engine`, `vdev`,
  profiles) contains no OS dependencies. Everything OS-specific lives behind traits in the
  `platform` crate (PAL), with implementations via `cfg(target_os)`. CI builds Linux **and Windows**
  from day one.
- **Device extensibility:** a new gamepad = a protocol module (`v1`/`switch`/
  `xinput` or a new one) + a declarative TOML description + per-model calibration; daemon
  sessions reuse the common frame-processing layer. The protocol layer is not tied to Flydigi.
- **Tests:** the parser — on fixtures; the engine — on a virtual clock (`Clock` trait);
  analog — property tests (proptest); integration — mock I/O + loopback; hardware — checklists.
- **Logging:** tracing everywhere; per-module EnvFilter; stderr + file rotation;
  protocol hex dumps at `trace` (feature-gated); latency metrics. The hot path
  (1000 Hz) is logged only at `trace`, which is off by default.
- The core does not depend on the UI; the UI (iced) is a thin IPC client.
- Every claim about the protocol is verified on hardware.
- Writing configs to the device — only with backup, read-back and confirmation.
- Latency goal: added delay < 1 ms.

---

## 2. Architecture

### Cargo workspace

```
flystation/
├── Cargo.toml               # workspace + shared dependencies (versions pinned)
├── rust-toolchain.toml      # stable + rustfmt/clippy
├── crates/
│   ├── flydigi-proto/       # protocol layer (cross-platform): discovery (hidapi),
│   │   │                    # normalized state, V1/Switch/XInput protocols
│   │   ├── src/
│   │   │   ├── state.rs         # DeviceState, Buttons (bitflags), Hat
│   │   │   ├── discovery.rs     # hidapi enumeration, Flydigi VID/PID filter
│   │   │   ├── v1.rs            # "old dialect": constants, parser, info/rumble commands
│   │   │   ├── switch.rs        # Nintendo Switch Pro: 0x30, subcommands, calibrations
│   │   │   └── xinput.rs        # evdev XInput: axes, buttons, hat
│   │   └── tests/fixtures/      # real report dumps (Phase 0)
│   ├── input-engine/        # mapping engine — PURE logic, no OS or I/O
│   │   ├── profile.rs           # serde/TOML profile model
│   │   ├── clock.rs             # Clock trait + SystemClock + VirtualClock (tests)
│   │   ├── activators.rs        # single/double/triple/long/start/release/toggle/turbo
│   │   ├── layers.rs            # Shift layers, shortcuts, slots
│   │   ├── combos.rs            # macros with pauses/rumble/breaks
│   │   ├── analog.rs            # deadzones, curves, zones
│   │   ├── gyro.rs              # gyro→mouse/stick, flick stick, virtual gyro
│   │   ├── stick_mouse.rs       # stick→mouse, mouse→stick
│   │   └── engine.rs            # frame assembly: layers → activators → zones → gyro → output
│   ├── vdev/                # cross-platform virtual device models
│   │   └── (xbox/ds4/switch layouts, axes/buttons, HID descriptors)
│   ├── platform/            # PAL: traits + cfg implementations
│   │   ├── lib.rs               # HidDevice/OutputBackend/HotplugMonitor/ForegroundApp traits
│   │   ├── linux.rs             # hidraw/evdev/uinput/udev, physical mouse, metrics (cfg linux)
│   │   └── windows.rs           # ViGEm/SendInput/HidHide/WM_DEVICECHANGE (cfg windows, phase 9)
│   ├── flystationd/         # daemon: hotplug, grab, hiding the physical device,
│   │   ├── main.rs              # session, engine hot path
│   │   ├── ipc.rs               # IPC server (Unix socket), SharedState, slots
│   │   └── logging.rs           # tracing init: stderr + rolling file + EnvFilter
│   ├── flystation-ipc/      # shared request/response types daemon ↔ CLI/UI
│   ├── flystation-cli/      # CLI (clap): info, status, dump, apply, rumble, led, logs
│   └── flystation-ui/       # iced GUI: Elm (Message/Update/View), IPC client,
│                            # canvas visualizer, tray (tray-icon)
├── contrib/                 # udev rules, systemd unit, environment.d (Linux);
│                            # later: Windows installer (ViGEmBus/HidHide)
├── packaging/               # PKGBUILD (AUR); later: Windows MSIX/NSIS
├── .github/workflows/ci.yml # ubuntu + windows matrix: fmt/clippy/test
└── docs/PROTOCOL-V4P.md     # verified protocol (Phase 0 output)
```

### Data flow

```
Vader 4 Pro (DInput, 04b4:2412, iface 2, 1000 Hz)
   │ hidapi read (cross-platform)
   ▼
flydigi-proto: v1/switch/xinput.parse_input → DeviceState {buttons, sticks, triggers, gyro, accel, hat}
   │ (+ command channel: 0xEC info, 0x0F rumble, config blobs)
   ▼
input-engine: profile → layers → activators (Clock) → combos/curves/zones/gyro
   │ OutputEvent (pad axes/buttons, key events, mouse motion)
   ▼
platform::output (PAL):
   Linux  → uinput (evdev) / uhid (DS4/Switch for Steam gyro)
   Windows→ ViGEmBus (vigem-client) / SendInput
   ▼
Games / Steam / SDL
   ▲
   └── FF/rumble → feedback → 0x0F command → physical pad
```

The physical device is hidden from SDL/Steam: Linux — exclusive grab + environment.d
ignore-hints; Windows — HidHide. No double input.

### Gamepad extensibility

- Protocols are separate modules (`v1`, `switch`, `xinput`); discovery selects the
  device by VID/PID (+ usage page `0xFFA0` for the V1 vendor interface).
- The daemon keeps one session per frame source (hidraw V1, hidraw Switch, evdev
  XInput); the common frame layer — macros, live state, rumble, metrics.
- Declarative TOML descriptions (like padctl) for button/axis layouts — allow
  adding device variants without code; the Rust driver handles protocol logic.
- `Capabilities` (which buttons/sensors exist) → the UI and engine adapt automatically.
- Per-model calibration (IMU scales) is stored separately from the code.
- Protocol generations V1/V2 are shared modules; a new pad of the same generation
  reuses the parser, differing only in the map/scales.

### IPC (daemon ↔ UI/CLI)

- Implemented on Linux via `std::os::unix::net::{UnixListener, UnixStream}`: a socket in `XDG_RUNTIME_DIR`, one request per connection.
- The format is newline-delimited JSON (serde), not JSON-RPC: requests `Ping`, `Status`, `ApplyProfile`, `ListProfiles`, `SaveProfile`, `Rumble`, LED/device-config operations and others; the shared request limit is `flystation_ipc::MAX_REQUEST_BYTES`.
- The daemon limits the number of concurrent connections and checks the peer uid via `SO_PEERCRED`.
- The UI (iced) is a thin client: synchronous IPC calls run via `spawn_blocking`, state is updated through subscriptions and polling.
- Windows named pipes are not implemented yet; that is part of phase 9, not an already-built dependency.

### Logging

- `tracing` spans/events in all crates; per-module targets.
- `tracing-subscriber` EnvFilter: `RUST_LOG` / config (e.g. `flydigi_proto=trace,input_engine=debug`).
- `tracing-appender`: file rotation in `dirs::state_dir()/flystation/logs` + stderr.
- `trace` level: hex dumps of reports and commands (feature `protocol-trace`, off by default).
- Metrics: latency (report timestamp → output event), polling rate, drops.
- CLI `flystation logs`, later — log viewing in the UI.

### Profiles (TOML, format implemented in phases 3–4)

```toml
name = "Shooter — gyro aim"
device = "vader4pro"

[[layers]]
name = "base"
[layers.map]
A  = { type = "button", code = "BTN_SOUTH" }
M1 = { type = "key", code = "KEY_LEFTSHIFT" }
M2 = { type = "turbo", code = "BTN_SOUTH", rate_hz = 10 }
M4 = { type = "shift", layer = "aim" }

[[layers]]
name = "aim"
[layers.map]
# gyro/zones/curves are added in Phases 3–4
```

---

## 3. Phases

Estimates are a guideline for part-time work. Each phase ends with a verifiable
result. The user has the gamepad — hardware tests follow checklists.
**Tests and logging are added in every phase, not as a separate phase.**

### Phase 0 — Protocol verification on hardware (1–2 weeks) ✅ Completed 2026-12-01

Goal: turn the ⚠️ items in RESEARCH.md into ✅ and obtain fixtures.

1. Connect the V4P in all modes (wired DInput, dongle DInput, XInput, BT);
   capture `lsusb`, descriptors (`/sys/bus/hid/devices/*/report_descriptor`),
   check `37d7:3001` and BT behavior.
2. Use the scaffold sniffer (`flystation dump` / example) to dump reports.
3. **Verify the button map** (SDL vs padctl): every button → byte/bit → `docs/PROTOCOL-V4P.md`.
4. The `0xEC` response: DeviceType (expecting 85/91/105), fw, battery, connection.
5. **Measure gyro/accel scales** (apex4-linux methodology); check axis signs.
6. Verify `0x0F` rumble (both motors + triggers).
7. Fixtures: idle, each button individually, full deflections, rotations → `tests/fixtures/`.

**Done when:** `PROTOCOL-V4P.md` contains the verified map + scales; the sniffer
decodes live input; fixtures are in the repo; parser unit tests on fixtures are green.

### Phase 1 — Device library `flydigi-proto` (1–2 weeks) ✅ Completed

- Discovery (hidapi, cross-platform): lookup by VID/PID + usage page `0xFFA0`.
- V1 parser (based on the verified map) → `DeviceState`; shared protocol layer.
- Commands: info (battery/fw/MAC/connection), dongle version, rumble.
- Reading config blobs (235/234/231/229/51 — format per flydigictl `dinput/` + dumps;
  **read-only** at first).
- `DeviceIo` trait (hidapi implementation + mock).
- **Logging**: tracing in the parser/commands; `protocol-trace` hex dumps.
- **Tests**: unit tests on fixtures; hardware integration.
- CLI: `flystation info`, `dump`, `rumble`.

**Done when:** `info` shows model/fw/battery/mode; `dump` shows full live
input; tests are green on Linux **and Windows** (CI).

### Phase 2 — Passthrough + virtual pad (1–2 weeks) → **M1** ✅ Completed 2026-12-02

- PAL `platform::linux`: uinput pad (evdev), hidraw grab, udev hotplug.
- Daemon: hiding the physical device (environment.d ignore-hints; udev unbinding of xpad
  for the specific interface, not globally).
- `vdev`: Xbox-like layout; all buttons (M1–M4 → BTN_TRIGGER_HAPPY1..4, C/Z → extra codes).
- FF passthrough: rumble from the game → `0x0F` (auto-stop watchdog).
- Reconnection/sleep/mode switching without crashing.
- **Tests**: loopback (created uinput → read via evdev → compared); latency < 1 ms.
- **Logging**: hotplug events, grab, errors; latency metric.

**Done when:** the game/Steam sees the virtual pad with ALL buttons, rumble
works, there is no double input, and the daemon survives hotplug. (The Windows backend is a stub; CI is green.)

### Phase 3 — Basic remapping + profiles (2–3 weeks) → **M2: reWASD Basic** ✅ Completed 2026-12-02

- [x] `input-engine`: button→button/key/mouse, mute, swap.
- [x] TOML profiles (serde), `flystation apply`, hot-reload.
- [x] Deadzones + stick/trigger curves.
- [x] Turbo and Toggle.
- [x] PAL: virtual keyboard/mouse (uinput).
- [x] **Tests**: profile roundtrip, curves (proptest), turbo/toggle on VirtualClock; overall `cargo test --workspace` — 49 passed, fmt and clippy `-D warnings` green.
- [x] Live verification on the Vader 4 Pro: M1 → KEY_R, M3 → BTN_LEFT, M4 → BTN_RIGHT; hot profile switching without restarting the daemon.

**Done when:** arbitrary remapping works in a game and the profile applies on the fly. — Done: remapping verified on live evdev devices, the profile applies on the fly.

### Phase 4 — Advanced engine (3–6 weeks) → **M3: reWASD Advanced** ✅ Completed 2026-12-02

- [x] Activators: single/double/triple/long/start/release, configurable timings; turbo/toggle.
- [x] Shift layers (up to 10), 2–4-button shortcuts, 4 slots with hotkeys.
- [x] Combos/macros: press/release/pause/rumble/break, loops.
- [x] Stick/trigger zones (up to 3 mappings).
- [x] Gyro→mouse/stick: per-axis sensitivity, deadzone, smoothing, activation, flick stick;
  virtual gyro.
- [x] Stick→mouse, mouse→stick.
- [x] Radial menu — completed in phase 4b.
- [x] **Tests**: activators/layers/combos on VirtualClock (deterministic time); gyro math.
- [x] Live verification on the Vader 4 Pro: tests 1–10 (passthrough, Double, Shift layer, combo, zones,
  gyro-aim, flick stick, slots, stick→mouse, mouse→stick).

**Done when:** reWASD-level scenarios work and are covered by tests. — Done: all items
are implemented and covered by tests (`cargo test --workspace` — 96 passed, fmt and clippy `-D warnings`
clean). Live tests passed; based on their results three bugs were fixed (zone button holding,
physical mouse selection, the loopback test with the daemon running). Details in `FIXES.txt`.

### Phase 4b — Radial menu (overlay) ✅ Completed 2026-12-09

- The menu is configured in the profile (`radial_menus`, 2–8 sectors); a button is assigned
  the Radial action in the button editor; the menu editor is the Radial panel in mapping.
- The menu stays open while the source button is held; the sector is selected with the right stick
  (sector 0 — up, then clockwise, deadzone 0.5). On button release,
  the sector's action fires as an 80 ms pulse (a key, a pad button or
  a mouse button) or launches a macro.
- The open menu and selected sector are sent by the daemon to the UI (`RadialLive`) and
  shown as a wheel in the FlyStation window. A separate layer-shell window over the game
  and mouse selection are not implemented; displaying it in the app window does not intercept in-game input.
- **Done:** the menu is invoked from the profile, and sector selection emulates the configured action.


### Phase 5 — Device configuration (2–4 weeks) → **M4: Space Station parity** ✅ Completed 2026-12-03

- [x] Config blob format (LED, JoyMapping/Curve, TriggerMapping; shared parsing of
  KeyMapping/MotionMapping/Macro/Motor from flydigictl beans.go).
- [x] **Write safety model**: backup → modification → staged chunked write →
  read-back → comparison → verifiable rollback.
- [x] CLI: `led show/steady/streamlined`, `stick-curve show/set`,
  `device-config backup/restore`.
- [x] **Tests**: backup/write/read-back/rollback on mock and on hardware.
- [x] **Logging**: every config write is an audit event.
- [x] Live verification: LED FF0000 applied and confirmed by read-back; restore returned
  mode 6; a repeat backup matched the original bit-for-bit; stick-curve unchanged.

**Done when:** LED and curves are configurable on the device and survive
reconnection; backup/restore works. — Done. Device-side macros
and motors were not surfaced in the GUI: that is a separate extension on top of the same safety layer.

### Phase 6 — iced GUI (3–6 weeks) ✅ Completed 2026-12-04

> Status: 6.0–6.7 implemented (scaffold, profiles, mapping, sticks/triggers/gyro,
> lighting and device config, combos, diagnostics and app settings,
> polish and live run). Per-app auto-profiles and tray — 6b.

- **iced** (version pinned in the workspace): Elm architecture, `Subscription` for
  the IPC state stream, `canvas` for pad visualization and the curve editor.
- Screens:
  1. **Device**: live visualization (buttons/sticks/triggers/gyro), battery, fw, mode; rumble test.
  2. **Mapping**: "click a button → assign an action", activators, layers, combo editor,
     graphical curve editor, gyro settings.
  3. **Profiles**: manager, import/export, per-app bindings.
  4. **Device (Space Station)**: LED editor, curves, macros.
  5. Tray (`tray-icon`) + quick profile switching.
- Per-app auto-profiles: PAL `foreground` (Linux: /proc + Wayland portals; Windows: GetForegroundWindow).
- **Tests**: UI update logic (pure Message→State functions), IPC client on mock.

**Done when:** the full cycle "created a profile with the mouse → applied it → playing" works without the CLI;
the UI builds and runs on Linux (Windows build in CI). — Done: the 6.7 live run
on the Vader 4 Pro was confirmed by the user; LED, mapping, key recording, combos,
X/Y and navigation were verified. The tray icon was not part of the required result and
remains in 6b.

### Phase 7 — Linux packaging and polish (1–2 weeks)

- PKGBUILD (AUR), systemd user service, udev rules, environment.d.
- Documentation: README, PROTOCOL-V4P.md, profile guide, troubleshooting.
- Stability: parser fuzzing, hotplug/sleep tests, logging (tracing).
- Release **v0.1 (Linux)**.

### Phase 8 — Device expansion (optional)

- Research on third-party pads and assessment without hardware: `docs/DEVICE_SUPPORT_RESEARCH.md`.
- **8a (first step):** a shared evdev backend + Sony DualShock 4 / DualSense via
  `hid-playstation` (the kernel already parses USB/BT, calibrations, touchpad, gyroscope);
  `dualshock4` / `dualsense` profiles, 0..255 normalization, button labels.
- XInput-compatible 8BitDo/GameSir in standard mode — auto-detection and
  documentation; vendor/DInput modes — only if testers are available.
- Flydigi old dialect: Vader 3 Pro, Apex 3/4, Direwolf 3/4 (shared framing;
  per-model gyro/accel scales, identification by device type 0xEC).
- New V2 generation: Apex 5/6, Vader 5 Pro (openflydigi PROTOCOL.md: acquire/heartbeat,
  unnumbered reports) — once a live device is available.
- Community profile library, crosshair overlay, device grouping.
- Every new pad — via a protocol module + TOML + calibration (no core changes).
- Support statuses in documentation/UI: `experimental` → `community-tested` → `verified`;
  do not raise above `experimental` without a live tester.

### Phase 9 — Windows port (after Linux v0.1)

- PAL `platform::windows`: ViGEmBus (vigem-client) for virtual pads, SendInput
  for kbd/mouse, HidHide for hiding the physical device, WM_DEVICECHANGE hotplug,
  GetForegroundWindow for per-app profiles.
- IPC: named pipes need to be implemented in the IPC transport; the current transport is Unix sockets.
- Autostart: Windows service / Run key; paths via dirs (%APPDATA%).
- Installer (MSIX/NSIS) with ViGEmBus/HidHide installation; documentation.
- **Tests**: the same unit/integration tests for the shared core + Windows loopback once the backend exists; CI windows checks the build and tests, but the Windows backend is still a stub with explicit errors.
- Release **v0.2 (Linux + Windows)**.

> Thanks to the PAL and the shared core, the port reduces to implementing `platform::windows`, the IPC transport and packaging; the engine, profiles and UI are reused without rewriting the core.

---

## 4. Matrix: "reWASD feature → phase"

| reWASD feature | Phase | Priority |
|---|---|---|
| Remap pad→buttons/keys/mouse | 3 | MVP |
| Virtual Xbox pad | 2 | MVP |
| Virtual DS4/Switch Pro (gyro in Steam) | 2/4 | MVP/Adv |
| Deadzones, response curves | 3 | MVP |
| Turbo, Toggle | 3 | MVP |
| Activators (double/triple/long/start/release) | 4 | Adv |
| Shift layers (up to 10), 2–4-button shortcuts | 4 | Adv |
| 4 slots + hotkeys | 4 | Adv |
| Combos with pauses/rumble/breaks | 4 | Adv |
| Stick/trigger zones (up to 3) | 4 | Adv |
| Gyro→mouse/stick, virtual gyro | 4 | Adv |
| Stick→mouse, mouse→stick | 4 | Adv |
| Radial menu | 4b/6 | Adv |
| Per-app auto-profiles | 6 | Adv |
| Community configs | 8 | Later |
| Rumble: configuration/test | 5 | MVP |
| LED/lighting (Space Station) | 5 | MVP |
| On-device configs | 5 | MVP |
| Battery in tray | 6 | MVP |
| Kbd/mouse→virtual pad | 4/8 | Adv |
| Device grouping, mobile app, crosshair | 8+ | Later |

---

## 5. Testing and verification

- **Unit**: parser on fixtures (every button/axis/gyro); engine on `VirtualClock`
  (activators, combos, layers); curves/zones — proptest.
- **Integration**: mock `DeviceIo` → engine → PAL output loopback (Linux: uinput/uhid →
  evdev; Windows: ViGEm test sink).
- **Hardware checklists** (user with the pad): every button in every mode; gyro
  (signs/scales); rumble (both motors + triggers); hotplug; sleep; mode switching; BT.
- **Latency**: physical report timestamp → output event; goal < 1 ms.
- **Compatibility**: Steam (Input on/off), SDL games, native evdev games, gamepad tester;
  absence of double input.
- **Write safety**: backup→write→read-back→rollback (mock → hardware).
- **CI**: GitHub Actions, ubuntu + windows matrix: `fmt --check`, `clippy -D warnings`,
  `test --workspace` — from day one.

---

## 6. Risks → mitigations (details in RESEARCH.md §6)

| Risk | Mitigation |
|---|---|
| SDL vs padctl button maps diverge | Phase 0: verify every button before writing the parser |
| IMU scales unknown/SDL is wrong | Phase 0: measurement using the apex4-linux methodology; calibration in the profile |
| Config blob format unclear | Read-only first; writing after RE + a safety model; backups |
| xpad/double input/Steam | grab + ignore-hints + udev interface unbinding; tests with Steam |
| BT without the vendor interface | Mode detection → honest limitation + a warning in the UI |
| Wayland overlays/auto-profiles | layer-shell; process-based fallback |
| Anti-cheat | Documentation; do not position as a bypass |
| Firmware changes behavior | fw in identity; per-fw fixtures; logs |
| **iced 0.x API churn** | Pin the version in the workspace; update deliberately; the UI is isolated from the core |
| **The Windows port drags on** | PAL + shared core + CI windows; the port = Phase 9: `platform::windows`, IPC transport and packaging, not a core rewrite |

---

## 7. Project structure (state after phase 6)

Cargo workspace: crates `flydigi-proto`, `input-engine`, `vdev`, `platform`,
`flystationd`, `flystation-cli`, `flystation-ui` (iced), `flystation-ipc`.
Implemented:
- `DeviceState`/`Buttons`/`Hat`, V1/Switch/XInput protocols, hidapi discovery.
- V1 parser (buttons, sticks, triggers, gyro), info/rumble/dongle version commands.
- PAL: Linux hidraw/evdev/uinput/udev hotplug, physical mouse, latency metrics;
  Windows — a stub (phase 9).
- Engine: profiles, activators, layers/shortcuts/slots, combos, zones, curves,
  gyro→mouse/stick, flick stick, stick→mouse, mouse→stick; `Clock`/`VirtualClock`.
- Daemon: hotplug, grab, profile manager, IPC (Unix socket), FF passthrough with watchdog,
  safe device config writes (backup → write → read-back → verifiable rollback).
- CLI (clap): `info`, `status`, `dump`, `buttons`, `gyro`, `passthrough`, `fftest`,
  `apply`, `profiles`, `current-profile`, `rumble`, `led`, `stick-curve`,
  `device-config backup/restore`, `logs`.
- UI (iced): overview, profiles, mapping with key recording, sticks/triggers, gyro and mouse,
  lighting and device config, combos, settings, diagnostics and logs.
- CI (ubuntu + windows), rust-toolchain, udev/systemd/environment.d in `contrib/`,
  GUI `.desktop` file.


Commands:
```bash
cargo build --workspace      # build (including the iced UI)
cargo test --workspace       # tests
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p flystationd     # daemon
cargo run -p flystation-cli -- status   # daemon state and metrics
cargo run -p flystation-cli -- apply profiles/advanced.toml
cargo run -p flystation-ui   # iced window
RUST_LOG=flydigi_proto=trace cargo run -p flystation-cli -- info
```

## 8. Next steps (updated 2026-12-15, audit of HEAD 859a16c)

The 2026-12-13 audit (stages A–D) is closed: P1/P2/P3 fixed, `app.rs` split into
`app/*`, retention/backoff/recovery model, CLI/IPC tests, MIT relicensing,
publication at github.com/RockMonk/flystation, tag **v0.1.0-alpha** + AppImage.
419 tests, clippy/fmt clean, CI (ubuntu+windows+audit+deny) green.

**Rumble patterns (owner's feature, 2026-12-15/16) — implemented, stages 1–5:**
the `RumblePattern` model + engine (binding on top of button mapping,
while_held/toggle modes, stop on release, looping), a global library shared across
profiles (daemon + IPC), the "Rumble patterns" UI builder, the "Rumble
on press" overlay in the button inspector, "Listen"/"Stop" preview (loops until Stop).
The backend was verified on hardware (Vader 4 Pro: looped feedback on RT, stop on
release). 436 tests. Docs: PROFILES.md, example `profiles/fps.toml`.
Remaining (stage 6): live verification of the full UI cycle by the owner.

1. **Vader 2 rumble — FIXED and verified on hardware (2026-12-15).** Root cause:
   V1 motors auto-stop — a single `0x0F` command produces a short pulse
   at any strength/duration. Fix: the daemon refreshes the command every 50 ms while
   rumble is active (`rumble_refresh_due`, following the Switch pattern); the CLI direct path too.
   Motor limits max→255 give the full strength range. The owner confirmed: strong
   continuous rumble, strength and duration are adjustable. 420 tests.
2. **Re-release — DONE (2026-12-16).** Tag **v0.1.1-alpha** published:
   AppImage `FlyStation-0.1.1-alpha-x86_64.AppImage` (GUI+daemon+CLI),
   reproducible build `packaging/build-appimage.sh`. Includes: rumble patterns,
   Vader 2 rumble fix, library-pattern assignment fix, English documentation
   (.en.md) and English code comments. Release notes EN+RU.
   Next frontier — the Windows port (see docs/NEXT_STEPS.en.md).
3. **Phase 7, remainder.** PKGBUILD/AUR — **unblocked** (upstream now exists:
   RockMonk/flystation); the systemd user service and udev/environment.d are already in
   `contrib/` + installation from the UI. Live hotplug/sleep tests on hardware.
4. **Live checks pending with the owner (raising statuses above experimental).**
   Native mode: helper installation (`sudo install … contrib/helper + sudoers`,
   group `flystation`) + bind/unbind on hardware; Vader 2 LED at 125/250/500 Hz;
   Apex 4 / Vader 3 Pro / Sony DS4/DualSense — awaiting testers (no hardware).
   Streamlined LED on V2 and V2 gyro scale calibration (2.0 °/s/LSB — an estimate).
5. **Phase 6b (on demand):** per-app auto-profiles (foreground-app tracking) and tray.
6. **Phase 8:** 8BitDo/GameSir XInput auto-detection; the Flydigi V2 generation
   (Apex 5/6, Vader 5 Pro — a different protocol, a live device is needed);
   community profile library, crosshair overlay. Virtual DS4/Switch/
   DualSense via uhid — output selector in the UI (switch-pro partially exists).
7. **Phase 9:** Windows port (ViGEmBus/SendInput/HidHide, named pipes,
   installer), v0.2 release. The PAL stub already compiles on Windows.

**Minor debts (non-blocking):** the V1 parser does not model motor limits
(145..154 in `macro_tail`) — editing via UI/CLI is unavailable, the fix was
a raw patch; CLI `led steady/streamlined` for V1 reads the LED blob first (does
not work on V2, the UI path works); radial sector selection uses the raw stick (documented).


**Working title** `flystation` — can be changed before the first release.
