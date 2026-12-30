# FlyStation Architecture

> English translation of [ARCHITECTURE.md](./ARCHITECTURE.md).

Date: 2026-12-13; updated after stages A–C of the 2026-12-13 audit and the Vader 2
work (rumble/config, 2026-12-13/14) — 8 crates, 419 tests.

FlyStation is a native Linux alternative to Flydigi Space Station + reWASD: the daemon reads
the physical gamepad, applies a mapping profile (buttons → keys/mouse/other buttons,
layers, activators, stick zones, combo macros, gyro → mouse/stick, radial menus) and delivers
the result to games through virtual devices. The gamepad's own configuration (lighting,
stick curves) is written back to the device over the Flydigi protocol with a
"backup → write → read-back → rollback" safety model.

---

## 1. Workspace layout

```
crates/
├── flydigi-proto/     4 164 lines — device protocols, pure parsing without I/O
├── input-engine/      8 003 lines — mapping engine, pure logic without I/O
├── platform/          2 906 lines — PAL: everything OS-specific (uinput/uhid/evdev/hidraw)
├── flystationd/       4 877 lines — daemon: device sessions, IPC server, config writing
├── flystation-ipc/    1 082 lines — shared IPC protocol (types + Unix socket client)
├── flystation-cli/    1 613 lines — CLI over IPC (+ standalone passthrough/fftest)
├── flystation-ui/    19 461 lines — GUI on iced
└── vdev/                150 lines — canonical key/mouse-button code lists
```

Dependencies point strictly downward: `flydigi-proto`, `input-engine`, `vdev` know nothing
about the OS; `platform` knows about the OS but not about the daemon; `flystationd` ties
everything together; `flystation-ui`/`flystation-cli` talk to the daemon only through
`flystation-ipc`. The core (`input-engine`) and the parsers (`flydigi-proto`) are fully
deterministic: time is passed explicitly (`now_ms`, `dt_ms`), tests run on `VirtualClock`.

### Crates and modules

**flydigi-proto** — protocols and state:
- `state.rs` — `DeviceState` (button bitflags `Buttons`, hat, sticks i16, triggers u8,
  gyro/accel f32), `Hat`, hat↔button conversions.
- `v1.rs` — the Flydigi V1 protocol (Vader 4 Pro/2/2 Pro, Apex 4, Vader 3 Pro):
  vendor report `0x04` (~1000 Hz dongle / ~500 Hz wired), per-model parsing of buttons and
  sensors (`V1Model`, determined from device info `0xEC`), the Vader 2's packed 12-bit gyro,
  config/LED requests, `parse_device_info` (battery, firmware, MAC).
- `config.rs` — the main config blob (command 235/234) and the LED blob (229/231):
  `ConfigReader` (blob assembly from packets by merging duplicates, timeouts, resync),
  `ConfigWriter`/`build_write_parcels`, `parse_config`/`serialize_config`,
  `parse_config_v1`/`serialize_config_v1`, `parse_led_config`, Basic LED patches.
- `switch.rs` — Switch Pro Controller: report `0x30`, USB handshake, subcommand responses,
  SPI stick calibrations, IMU, HD rumble, player LED.
- `xinput.rs` — the xpad evdev layout (the Vader 4 Pro XInput dongle `045e:028e` and generic
  XInput pads): accumulated state from evdev events.
- `sony.rs` — DualShock 4 / DualSense / DualSense Edge via evdev `hid-playstation`:
  standard button layout, axis normalization via AbsInfo, Motion Sensors
  (gyro 1/1024 °/s, accel 1/8192 g), digital LT/RT from an analog threshold.
- `discovery.rs` — device discovery by VID/PID (hidraw and evdev), the supported-device list.

**input-engine** — the mapping engine:
- `profile.rs` — the profile model (TOML, serde, `deny_unknown_fields`), `validate()`,
  legacy-field migrations, button-name canonicalization, `profile_matches_connected`,
  `default_for_connected_kind`, radial menus, `ActivatorBinding`, slots, shortcuts.
- `engine.rs` — the frame `process_with_dt(input, now_ms, dt_ms) -> OutputFrame`:
  layers/Shift chains, activators (single/double/triple/long/start/release) and
  extra activator bindings, stick/trigger zones, combo players,
  radial menus, the gyro processor, stick↔mouse, owners of held codes
  (`Owner::{Layer(idx), Zone, Combo, Radial, Binding}`), ordered press/release
  events, `release_held()`/`set_profile() -> ReleaseBatch`.
- `activators.rs`, `layers.rs`, `combos.rs`, `analog.rs` (curves, deadzone, zones),
  `gyro.rs` (gyro → mouse/stick, Always/Hold/Toggle activation, float sanitization),
  `stick_mouse.rs` (independent left/right stick settings, mouse → stick with decay),
  `radial.rs` (sector by stick angle), `clock.rs` (`Clock`, `VirtualClock`).

**platform** — the PAL (`lib.rs`: traits `VirtualPad`, `Keyboard`, `Mouse`, `HidDevice`,
`HotplugMonitor`, `RumbleMixer`, `PlatformError` preserving `io::ErrorKind`):
- `linux.rs` — `LinuxPad` (uinput Xbox 360), `LinuxSwitchPad` (uhid Switch Pro:
  report 0x30, subcommand/SPI responses, HD rumble), `LinuxKeyboard`/`LinuxMouse`
  (uinput), `HidRaw` (vendor-interface read/write, best-effort grab with a latch
  recording that grab is unsupported), `XInputPad`/`SonyPad` (evdev + FF_RUMBLE),
  `UdevHotplug`, the physical mouse for mouse→stick, `FfRumbleSender`.
- `windows.rs` — the Windows backend (stages W0–W7): virtual Xbox 360 via ViGEmBus, virtual keyboard/mouse via SendInput, physical-pad hiding via HidHide, WM_DEVICECHANGE hotplug, XInput input. The only honest stub is the physical mouse (Raw Input), which returns `Unsupported`.

**flystationd** — the daemon:
- `main.rs` — discovery + hotplug, three session kinds (V1 hidraw, Switch hidraw,
  evdev XInput/Sony), polling pacing (auto/125/250/500/1000 Hz), stall watchdog,
  latency metrics, live-state publication (30 Hz), output mute, the event buffer
  for macro recording, profile application, virtual pad switching
  (`output_device`), the rumble mixer (game FF + combos + IPC test).
- `ipc.rs` — the Unix socket server: JSON-lines, peercred fail-closed, message-size
  and connection-count limits, deadlines; a device-operation queue with TTL; atomic
  profile writes; slots (`slots.toml`).
- `device_op.rs` — the config/LED write safety model: a chunked operation that does not
  freeze input (`DeviceOpRunner`), an on-disk intent journal, recovery/rollback at
  startup, read-back with verification, rollback with verification.
- `hid_visibility.rs` — automatic hiding/restoring of the Flydigi V1 game HID interface
  (bind/unbind via the root helper `sudo -n`, a background thread with a timeout,
  sysfs scan throttling).
- `logging.rs` — tracing: stderr + daily file rotation, `RUST_LOG`.

**flystation-ipc** — request/response types (`Request`/`Response`, `DaemonStatus`,
`LiveState`, `MotionSettings`, `DeviceInfo`, `InputEvent`…), `PROTOCOL_VERSION`,
a 256 KiB per-request limit, the synchronous `request()` client with a timeout.

**flystation-cli** — commands: status/info/profile/apply/save/list/delete/slot/
led/config/backup/restore/stick-curve/rumble/mute/polling/logs/passthrough/fftest.
Writes go only through the daemon; standalone direct HID is under `--force-direct` with a guard.

**flystation-ui** — the GUI on iced (Wayland/X11):
- `app.rs` + `app/*` — the `FlyStation` state, `Message`/`Page` types, the section shell
  (Profiles / Mapping / Lighting / Settings + context panels),
  the profile draft with undo/redo and an explicit "Apply", toasts, the command palette,
  button capture, macro recording, daemon polling with an in-flight guard and seq protection.
  The monolith was split (2026-12-13 audit, stage C): `app.rs` — types and the
  update/view dispatchers; `app/update.rs` — the common message dispatcher; `app/update_*.rs` —
  section handlers (profiles/layout/analog/settings/combos/radial/rumble/
  device/motion); `app/tasks.rs` — IPC tasks; `app/subscription.rs` — timers
  and hotkeys; `app/helpers.rs` — shared helpers and capability functions;
  `app/view_*.rs` — views (chrome/mapping/overview/profiles/nav);
  `app/tests.rs` — shell tests. All files < 2000 lines.
- `pages/*` — view pages: layout (vector pad + assignment inspector),
  analog (sticks/triggers/zones/curves), combos, radial (editor + overlay),
  device (info/lighting), motion (gyro/stick↔mouse), profiles, rumble, settings
  (service, polling, language), overview.
- `widgets/*` — `pad_diagram` (vector pad drawings with live highlighting),
  `curve_view`, `stick_view`, `icon`, `number_field`.
- `adapter.rs` — the `DeviceBackend` trait + `DaemonBackend`/`MockBackend`
  (`FLYSTATION_UI_MOCK=1`), capability-driven UI (`Capabilities` by device type
  and V1 model: gyro/LED/paddles/frequencies/output kinds).
- `draft.rs` — `ProfileDraft` (baseline + edits + undo/redo, `mark_saved`).
- `macro_recorder.rs` — converts daemon events into combo steps (timings, analog).
- `ipc_client.rs` — async IPC calls via `spawn_blocking`.
- `service.rs` — install/remove the systemd user unit (atomic write,
  systemd escaping of ExecStart), start/stop.
- `daemon_launch.rs` — detached daemon launch without a unit.
- `theme.rs`, `i18n.rs`, `keymap.rs`, `number_edit.rs`.

**vdev** — the single source of truth for codes: `KEY_NAMES` (~90 keys),
`MOUSE_BUTTON_NAMES` (including wheel pseudo-buttons), profile and uinput validation.

---

## 2. Data flow

```
Physical gamepad
   │  hidraw (Flydigi V1 vendor iface 2, Switch Pro)
   │  evdev  (XInput dongle, Sony hid-playstation)
   ▼
flydigi-proto: report/event parser → DeviceState
   ▼
flystationd: session (pacing, stall watchdog, metrics)
   │  DeviceState + profile from IPC
   ▼
input-engine: process_with_dt → OutputFrame
   │  virtual pad (buttons/axes/hat/gyro)
   │  keyboard/mouse events (ordered press/release)
   │  rumble commands, radial snapshot, live-state
   ▼
platform: uinput Xbox 360 / uhid Switch Pro / uinput kbd+mouse
   ▼
Game (sees only virtual devices)

Reverse: game → FF on the virtual pad → RumbleMixer (max of channels,
profile level, combos, IPC test) → hidraw packet / evdev FF_RUMBLE / HD rumble
→ physical gamepad.
```

In parallel: UI/CLI ⇄ daemon over IPC (Unix socket, JSON-lines) — status, live-state
at 30 Hz, profiles, device config writes, mute, polling, events for macros.

### Daemon session lifecycle

1. Discovery (1 s polling) + udev hotplug (hidraw add/bind/remove/unbind, dedup
   of interfaces of the same device) find a supported device.
2. A session is opened by kind: V1 hidraw / Switch hidraw / evdev (XInput, Sony).
   For V1 a device info request (`0xEC`) is sent immediately — model, battery, firmware.
3. Hot loop: read reports (auto — per event; 125/250/500 Hz pacing —
   drain the batch once per period) → parse → engine → virtual devices →
   rumble → metrics → live-state (30 Hz) → the IPC device-operation queue.
4. The profile is applied from `pending_profile` (validation + device-type
   match); when `output_device` changes, the virtual pad is recreated
   (uinput ↔ uhid ↔ destroyed in native).
5. Disconnect/I/O error → the session ends, held codes are released
   (`ReleaseBatch`), the grab is released, state is cleaned up; the daemon waits for reconnect.
6. At V1 session start the journal of an unfinished config write is checked —
   if present, a verified rollback runs before normal operation begins.

**Polling rate is host-side processing only.** `SetPollingRate` paces the
daemon loop (decimation: the last report of each period is processed). The
gamepad's own report rate never changes: Flydigi V1 has no such command or
config field — the rate is fixed by firmware and connection (Vader 2:
DInput ~100 Hz, XInput ~200 Hz; V4P: dongle ~1000 Hz, USB ~500 Hz). A target
above the native stream rate is a no-op; in `native` output mode the
setting does not affect the game's input at all. The UI shows the measured
rate and warns when the target is above the stream (2026-12-19).

### Output modes (`output_device` in the profile)

- `xinput` — a virtual Xbox 360 via uinput (the default).
- `switch-pro` — a virtual Switch Pro via uhid (gyro is visible to Steam/Switch emulators).
- `native` — no virtual pad; the physical grab is released, the Flydigi V1 game interface
  is returned to the hid-generic driver via the root helper; the profile adds
  only keyboard/mouse on top of the game's native input.

### Hiding the physical device (no double input)

- Kernel 7.x (CachyOS): `HIDIOCGRAB` was removed → the udev rule `70-flystation.rules`
  unbinds the game interface (iface 0, `HID_PHYS .../input0`) from hid-generic on
  connect; the daemon's vendor interface (iface 2) and the mouse (iface 1) are left alone.
  In native mode the daemon returns iface 0 via the `flystation-hid-switch` helper
  (`sudo -n`, sudoers for the `%flystation` group), and unbinds it again when leaving native.
- Additionally, `environment.d/flystation.conf` tells SDL/Steam to ignore
  the physical VID/PIDs (statically, for the whole session).
- Switch Pro and Sony/XInput: evdev grab (`EVIOCGRAB`) + SDL ignore for Switch.

---

## 3. Mapping engine: key decisions

- **Code owners.** Every held keyboard/mouse code belongs to a source
  (`Owner::Layer(idx)`, `Zone`, `Combo`, `Radial`, `Binding`). Release happens only
  when the owner releases — two sources of the same code don't break each other.
- **Ordered events.** Frame events are collected into a single list in generation
  order (press/release are not reordered) — swap scenarios are correct.
- **Two-phase remap.** First all mapped sources are removed from `out_buttons`,
  then the targets are applied — an A↔B swap works.
- **Layers and Shift.** A base layer + Shift chains (cycle protection), switching
  shortcuts, profile slots (1–4) with hotkeys. A layer change releases everything the
  previous layer held; Shift sources don't leak into the virtual pad.
- **Activators.** A per-frame state machine: Start/Single/Double/Triple/Long/Release;
  `activator_bindings` — multiple actions on one button with different activators.
  Single fires after the double-press wait window — so the engine is also called on
  frames with no input change.
- **Zones.** Radial/directional stick and trigger zones with actions
  (key/mouse/button/shift/combo/radial/turbo/toggle), per-axis curves and deadzone.
- **Combos/macros.** A step player (press/release/pause/rumble/stick/trigger/break,
  repeat 0 = infinite); one pass of steps per frame — infinite combos don't hang the loop.
  Recording from the gamepad: the daemon writes a ring buffer of events (buttons + analog
  with deadband), the UI converts them into steps with timings; during recording output is
  muted (mute with TTL).
- **Gyro.** A processor with sub-pixel remainder accumulation, float sanitization on input,
  Always/Hold/Toggle activation + a master switch via GyroOn/Off/Toggle actions;
  the target is mouse or stick. Stick↔mouse — independent settings for both sticks.
- **Radial menus.** A source button opens the menu, the right stick selects a sector
  (8 sectors, deadzone 0.5), the action fires as a pulse on release;
  the menu snapshot is published to the UI overlay.
- **Release safety.** `release_held()` (mute) and `set_profile()` return a
  `ReleaseBatch` — the daemon must deliver the releases to the PAL, otherwise codes stick.

---

## 4. Device configuration writing (safety model)

The Flydigi V1 protocol: the main config is a 520-byte blob (V1) / 1024 (V2 format),
commands 235 (read) / 234 (write); the V4P LED blob — 229/231. The dongle loses ~15%
of packets, so:

1. **Backup** of the current blob (read by merging duplicates, `ConfigReader`).
2. **Intent journal** on disk (phase + backup path) — survives the daemon being killed.
3. **Write** in chunks (`DeviceOpRunner.tick` in the hot loop, input is not frozen):
   packet → ACK (exact number) → next; timeouts, retries, skipping lost ones.
4. **Read-back** and bit-by-bit comparison with the expected blob.
5. **Rollback** on mismatch/error — writing the backup back with verification.
6. **Recovery at startup**: journal → rollback before normal operation begins.

Per-model write gates: V4P/Unknown — config and LED blob; Vader 2/2 Pro — only
the Basic LED patch in the main config (verified on hardware); Apex 4/Vader 3 Pro —
read-only. Queued operations have a TTL and check connectivity.

---

## 5. IPC

Unix socket `$XDG_RUNTIME_DIR/flystation/daemon.sock` (fallback — the state directory),
mode 0600, peercred fail-closed (own uid only), a 64 KiB per-message limit,
a connection limit, read/write deadlines, JSON-lines with `protocol_version`.
The client (`flystation-ipc::request`) is synchronous with a timeout; the UI calls it via
`spawn_blocking`. Main requests: Status, CurrentProfile, DeviceInfo,
GetLiveState, ApplyProfile, SaveProfile, ListProfiles, GetProfile/DeleteProfile,
Get/SetLedConfig, SetLedSteady/Streamlined, Get/SetDeviceConfig, SetMotionSettings,
Rumble, SetOutputMute, SetPollingRate, GetInputEvents, Export/ImportProfile.

---

## 6. UI: key decisions

- **Draft + explicit "Apply".** All edits live in `ProfileDraft` (undo/redo,
  `is_dirty`); "Apply" sends the TOML to the daemon, "Save" writes the file; an applied
  draft becomes the new baseline (`mark_saved`).
- **Capability-driven.** Sections and fields are enabled/hidden according to the connected
  device's `Capabilities` (gyro, LED blob, paddles, C/Z, frequencies, output kinds).
- **Race-free polling.** An in-flight guard + a monotonic seq: stale responses
  are ignored; the errors "daemon unavailable / device not connected / profile
  not applied" are distinguishable.
- **A single backend adapter.** The `DeviceBackend` trait: the real daemon and a mock on the
  same types — the UI is tested without a daemon (`app/tests.rs` + module tests, 121 crate tests).
- **Vector graphics.** Pads are drawn programmatically (`pad_diagram`, ~960 lines):
  live button highlighting, assignment badges, sticks/triggers/hat; separate drawings
  for V4P/V2/Apex/Switch/Sony.

---

## 7. Tests, build, CI

- 419 tests: flydigi-proto 64 + 11 (proptest fuzzing of the parsers, range 0..=64 bytes),
  input-engine 132 + 1 (VirtualClock, property tests for owners/zones; hot_path_alloc —
  an allocation counter: 0 over 1000 frames), flystation-ui 121 (update tests for
  draft/polling/capture + profile import/export), flystationd 35
  (mock-device device_op, recovery journal, IPC slow-loris/peercred/limits),
  platform 25 (uinput loopback, FF tracker, hotplug), flystation-ipc 16
  (client against a mock server: roundtrip/timeout/disconnect/limits),
  flystation-cli 4 + 9 (pure functions; exit codes/guard/writes on a mock socket,
  restore of the V1 blob version 0.1), vdev 1.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` — clean.
- CI (GitHub Actions): an ubuntu + windows matrix (fmt/clippy/test), separate jobs
  for `cargo audit` and `cargo deny`; actions pinned by SHA, `permissions: contents: read`.
- Windows: the workspace compiles (cfg-gating of unix-only modules), the PAL backend is
  a full implementation (ViGEmBus/SendInput/HidHide/hotplug/XInput), hardware-verified;
  only the physical mouse (Raw Input) is unimplemented.
- The log of all fixes — `FIXES.txt` at the root; audits — `AUDIT-*.md`.

## 8. Known limitations (honestly)

- Native for Switch Pro requires manually removing `0x057e/0x2009` from
  SDL_GAMECONTROLLER_IGNORE_DEVICES (the daemon warns in the log). Flydigi
  is hidden by udev unbinding of iface 0 — a static ignore is not needed for them
  and was removed from contrib (stage A of the 2026-12-13 audit).
- The udev hotplug monitor covers only hidraw (Flydigi V1, Switch Pro);
  XInput/Sony (evdev) are discovered by one-second polling (P3-5: extending
  to the input subsystem is deferred — it needs filtering of our own virtual
  devices and remove handling on udev unbind).
- Radial menus select a sector from the raw right stick (profile deadzone/curves
  are not applied; threshold 0.5) — a deliberate decision, see PROFILES.md.
- Apex 4 / Vader 3 Pro / Sony — experimental status: part was verified on
  the user's hardware (Vader 2 LED), the rest awaits testers.
- PKGBUILD/AUR deferred (no upstream address); release v0.1 is not tagged.
- Per-app profiles are not implemented (phase 6b). The tray is implemented cross-platform
  (ksni on Linux, native on Windows).
