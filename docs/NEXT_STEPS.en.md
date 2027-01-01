# FlyStation — current state and implementation plan

> Status after v0.4.0-alpha (2027-01-01): Flydigi V1 config/LED writes and
> the sleep timer enabled on Windows (hardware-verified), Sony sessions via
> hidapi (experimental), the daemon's own virtual XInput pad hidden from the
> device list; UI performance work (geometry caches, adaptive polling, smooth
> resize) and the 2026-12-30/31 audit fixes; all Linux hardware checks closed.
> Change journal: [FIXES.txt](../FIXES.txt).
> Russian version: [NEXT_STEPS.md](./NEXT_STEPS.md).

## 1. Done and verified

### Platforms and port
- **Linux** — primary platform; AppImage (reproducible
  `packaging/build-appimage.sh`), GUI + daemon + CLI.
- **Windows 11 x64** — port W0–W7b done and hardware-verified
  (2026-12-17/18): hidapi V1 reads, ViGEmBus Xbox 360, SendInput, HidHide,
  WM_DEVICECHANGE hotplug, named-pipe IPC, XInput and Switch Pro sessions,
  Inno Setup installer + portable ZIP. The 2026-12-18 audit was closed by
  stages A/B/C. Details: [WINDOWS.en.md](./WINDOWS.en.md).
- **Release v0.3.0-alpha** — one combined release (Linux AppImage + Windows
  zip + Setup.exe), marked Latest, RU/EN notes + SHA256 + a "Device & protocol
  support" section.
- **Release v0.3.2-alpha** — one combined release (Linux AppImage + Windows
  zip + Setup.exe), marked Latest: Vader 4 Pro sleep timer (0–30 min slider,
  0 = never, Settings tab), DInput command 242, safety model.
- **Release v0.3.5-alpha** — one combined release (Linux AppImage + Windows
  zip + Setup.exe), marked Latest: high-contrast light theme, full RU/EN
  localization, status-bar notifications, resizable sidebar, single-instance
  GUI, and numpad keys.
- **Release v0.4.0-alpha** — one combined release (Linux AppImage + Windows
  zip + Setup.exe), marked Latest: Windows config/LED/sleep enabled after
  hardware verification, Sony sessions via hidapi (experimental), UI
  performance work, the 2026-12-30/31 audit fixes, and all Linux hardware
  checks closed.

### Functionality (all test-covered, 638 automated tests)
- Profile logic (phase 1): file-stem identity, auto-select/create/switch per
  device, separate Sticks/Triggers tabs, profile retarget to the connected device.
- Independent **Save / Apply / Discard** in the left block.
- **Multiple gamepads (phase 2)**: enumeration of all pads, active-pad switcher
  in the top bar (Auto / specific), a single active output.
  **Live-verified 2026-12-21: Vader 2 + Vader 4 Pro — selection and apply work.**
- Gyro→stick: side/merge/filter/deadzone/curve, game-channel compensation,
  dt-based smoothing, **small-movement precision `stick_precision`**.
  **Live-checked 2026-12-21**; per the feedback ("no difference above 0.10")
  the range was redesigned: input gate lowered by up to 90% + a wide soft knee
  + a micro-gain of fine deflections (up to 4×) + a lowered deflection deadzone —
  the effect is perceptible across the whole 0..1 range.
- Rumble patterns: 12 built-in library entries, constructor, preview, button
  bindings. **Live-verified 2026-12-21 on Vader 4 Pro / Vader 2.**
  New (2026-12-21): **pattern bindings on analog zones** (`rumble:<name>`):
  plays on zone entry, stops on exit — works on Vader 2 analog triggers with
  no digital RT/LT edge.
- Output-mode truth: applied `output_device` in status, native-semantics
  banners, apply toast, CLI gyro-stick flags.
- New (2026-12-21): **system tray icon** — right-click "Show FlyStation" /
  "Exit" (graceful daemon stop), close-to-tray, graceful fallback without an
  SNI shell; ksni (pure-Rust D-Bus) on Linux, native tray on Windows (§2.2).
- New (2026-12-21): **V4P gyro signs (V1 DInput) fixed** to the V2/Switch Pro
  convention; manual inversions in old profiles must be removed (§2.3).
- New (2026-12-26/27): **Vader 4 Pro sleep timer** — 0–30 min slider (0 =
  never) in Settings via DInput command 242, daemon safety model, CLI;
  live-verified (all 0..30 read-back, real sleep/wake, §2.1).
- New in v0.3.5-alpha: **high-contrast light theme** with white cards and
  stronger borders/semantic colors; **full RU/EN localization** for pages,
  errors, and the tray; queued animated notifications in the status bar;
  resizable sidebar with draft actions always visible; single-instance GUI;
  numpad keys in Linux and Windows mappings.

### Owner live checks 2026-12-21 (summary)
| What | Result |
|---|---|
| Multi-gamepad V2 + V4P (select/apply) | ✅ works |
| Small-movement precision | ✅ works; the >0.10 range was redesigned (see above) |
| Rumble patterns V4P / V2 | ✅ works, applies |
| Gyro on Vader 2 | ✅ works correctly |
| Overall rumble level V2 | ✅ adjustable, works |
| LED streamlined V2 | ✅ works; the speed range was shifted slower (0 → period 28 ≈ 4× slower than before, 100 → 5 instead of 0) — **needs a repeat live check** |
| V4P gyro axes (V1 DInput) | ✅ default signs fixed (V2/Switch Pro convention: pitch down+, yaw right+, roll right+); **needs a live re-check and removal of manual `invert_x`/`invert_y` from profiles** (§2.3) |
| Windows regression | ⏳ checklist in progress; on 2027-01-01 build/tests, config/LED/sleep read-back, visual LED and power-cycle persistence, real sleep/wake, and virtual XInput pad exclusion from the device list were verified |
| Apex 4 / Vader 3 Pro / Sony | ⛔ owner has no devices — stay experimental |

## 2. Implementation plan (new from the 2026-12-21 feedback)

### 2.1. Pad idle-sleep timer (0–30 min slider, 0 = never) — implemented and verified (2026-12-26/27)
Owner question: can we add a pad sleep-timeout setting? The config blobs have no
such field — the timer lives in a separate Flydigi DInput command `242` (0xF2),
found by decompiling the official SpaceStationService 4.2.3.1: status read
`[05 F2 03 …]` (reply `04 ff f0 f2 03 …`, minutes in `raw[5]`), write
`[05 F2 02 <minutes> …]` (no checksum, the pad sends no ACK). The official app
values: 0 = never, 1, 5, 15, 60, 180 min; the UI uses a 0–30 min slider
(0 = never), and every value 0..30 was confirmed by read-back on hardware.

Implemented:
- protocol `flydigi-proto/src/sleep.rs` (pure request builders / reply parser, tests);
- daemon `flystationd/src/sleep_op.rs` — a separate `SleepOpRunner` (not ConfigOp):
  read → 1-byte backup `sleep-<stamp>.bin` → intent journal
  `pending-device-write.txt` with `kind=sleep` → write → settle → read-back →
  on mismatch roll back to the backup and verify the rollback; a verified
  rollback clears the journal, an unverified one keeps it;
  `recovery_op_from_journal` understands `kind=sleep` and starts `RollbackSleep`
  at session start; `prune_backups` counts and protects `sleep-*` files;
- gate only for Vader 4 Pro (`f4`: DeviceType 85/91/105); unknown models and
  other V1/non-V1 are refused (`device_op_sleep_gate_error`);
- IPC `GetSleepTimeout { force }` / `SetSleepTimeout { minutes }` +
  `Response::sleep_timeout_minutes`, dedicated `sleep_timeout_minutes` /
  `sleep_error` slots, error routing via `DeviceOpKind { Led, Config, Sleep }`;
- CLI `flystation-cli device-config sleep-get` / `sleep-set <minutes>` (0..30 or
  60/180); daemon/protocol validation — `0..=30` plus the official presets 60/180;
- UI: `has_sleep_timer` capability (V4P only), "Gamepad sleep timer" card on the
  Settings tab: 0–30 min slider with a "0 — never" note, written on slider
  release (dragging only updates the draft), "Read from device", toasts/errors,
  auto-load on opening Settings and on connect.

Live-verified (Vader 4 Pro fw 6.9.3.3, USB connection, 2026-12-26):
- every slider value 0..30 (raw HID write + status read-back) and all 6
  official values (0/1/5/15/60/180) through the daemon/CLI → read-back equals
  the requested value, `sleep-get` returns the same value;
- real sleep: timer 1 min → after ~1–2 min idle the pad disconnected from USB
  (the daemon saw the device loss); a button press woke it, the pad reconnected,
  `sleep-get` read 1 min (the value survived sleep/wake);
- 0 = "never": after setting 0 the pad stayed connected for >3 min idle
  (1000 Hz frames kept flowing);
- journal recovery: with the value at 15 a `kind=sleep` journal with a 180 backup
  was planted → daemon restart → verified rollback to 180, journal cleared,
  `sleep-get` returned 180;
- tests: 600 passed (incl. 5 sleep proto tests, 5 `SleepOpRunner` tests, sleep
  journal/backups, IPC gate and queue, capability/UI, slider/draft/CLI); clippy
  `-D warnings` for linux-gnu and x86_64-pc-windows-msvc, fmt, headless GUI
  smoke — clean.
- Windows: timer commands are enabled together with Flydigi V1 config/LED;
  on 2027-01-01 a Vader 4 Pro verified `sleep-get`, 5 → 6 → 5 minute writes
  with read-back, and real sleep with a 1-minute timer: the pad disconnected
  after inactivity, reconnected after waking with the value retained, and was
  then restored to 5 minutes.

### 2.2. Tray icon — implemented (2026-12-21, awaits a live check)
A tray icon with right-click → Exit is implemented:
- The `tray-icon` 0.28 crate with the **ksni** feature on Linux — a pure-Rust
  StatusNotifierItem over D-Bus, no GTK/libappindicator (no host libraries or
  CI apt packages needed). Windows — native Shell_NotifyIcon.
- The icon is embedded in the binary (`packaging/flystation-128.png` via `image`).
- A dedicated tray thread: Win32 message loop (Windows) / keeping the ksni
  service alive (Linux); communication with the iced app via the global
  muda/tray-icon receivers, polled by a subscription at 10 Hz.
- Right-click menu: "Show FlyStation", "Exit". Exit performs a graceful daemon
  stop (`service::stop()`, like the Settings "Stop" button), then the UI exits;
  even if the daemon is absent or fails to stop, the UI does not hang. A left
  click on the icon also shows the window.
- Close-to-tray (fix 2026-12-22): the window close button **closes the
  window**; the app keeps running in the tray — the UI now runs as an iced
  daemon (survives zero windows); "Show FlyStation" opens a fresh window with
  the same settings. Hiding via `Mode::Hidden` is impossible on Wayland
  (winit's `set_visible` is a no-op — the close button silently did nothing),
  so the window is really closed and recreated. If the tray cannot be created
  (no SNI shell, headless) — graceful fallback: the close button exits as
  before. Mock/smoke never creates a tray.
- Linux/Wayland caveats: needs an SNI-capable shell (KDE Plasma, waybar, etc.;
  GNOME needs the AppIndicator extension). The AppImage needs no extra
  libraries.
- Tests: menu mapping, icon decoding, the mock gate, close/show/exit messages
  are unit-tested. Live checklists Linux (X11 + Wayland KDE/GNOME) and
  Windows — owner.

### 2.3. Vader 4 Pro gyro axis signs (V1 DInput) — fixed (2026-12-21)
Owner report: X/Y inverted (Z not checked). Root cause was in code:
`V1Model::gyro_scale()` used SDL-inverted signs for V4P, while the Vader 2
(packed) and Switch Pro paths have hardware-confirmed signs giving
"yaw>0 → right, pitch>0 → down". Fixed: V4P (and the Unknown V1 model) now use
positive signs of the same convention (pitch down+, yaw right+, roll right+ —
roll aligned with Switch Pro, not live-verified on V1). Vader 3 Pro keeps the
SDL minuses until hardware verification; Apex 4 / Vader 2 untouched. Parsing
tests added. **OWNER-CONFIRMED (2026-12-22):** the manual `invert_x`/`invert_y`
were removed from the V4P profiles — "the gyro on the Vader 4 Pro works
correctly". Roll was not separately live-checked on V1.

### 2.4. Live check of the new LED streamlined range (Vader 2)
The period range moved from the effective 7..0 to 28..5 (entirely inside the
historical 0..50 byte span — no unverified firmware territory). The owner
checks the feel: 0 ≈ 4× slower than the old 0, 100 significantly slower than
the old 100. If needed, tune the constants (one function + tests).

### 2.5. LED feedback 2026-12-22/23: V2 fixes + persistence (research)
**Fix 1 (V2 steady stays pulsing) — DONE + OWNER-CONFIRMED.** The first attempt
(commit 47cdc55) set mode 5 per the flydigictl enum — that turned out WRONG for
V1. A live check on a Vader 2 (fw 6155, 2.4G dongle) showed the **V1 Basic LED
mode enum is different from the V4P NewLedConfig one**: mode 0 = static, mode 1 =
streamlined, mode 5 = a pulsing mode (period>0 pulses, period=0 turns the LED
off). `SetLedV1Steady` now sets **mode=0 and period=0**. Owner confirmed a steady
colour via the UI. Tests: mode 0 + period 0 from a backup, and a "pulsing mode 5
→ static 0" regression. **Lesson: do not carry the V4P NewLedConfig enum over to
the V1 Basic LED.**
**Fix A (V2 "failed to write config, read-back mismatch") — DONE.** Root cause:
the 2.4G link drops ~15–20% of the read-235 packets, mostly the tail (indices
~36..49); the head 0..35 and footer 50..52 arrive reliably. The pad sends **53
packets (0..52)**; we need 0..51 (520 bytes) and ignore the extra footer. The
reader tops up across attempts, but the old "3 no-progress attempts" limit gave
up right before the last packet landed → rollback → the write appeared to fail.
Now `MAX_READ_ATTEMPTS` 3→12, `MAX_TOTAL_READ_ATTEMPTS` 20→40, `SETTLE`
300→150ms. A successful read returns the instant the blob completes (the budget
only bounds the failure path), so this does not slow success down. A read can
take ~10–20s — the CLI poll deadline was raised 15→60s (the UI already waits up
to 60s). Regression test: the last packet landing after 5 empty rounds. LED
writes now go through (confirmed).
**Fix 2 (V4P streamlined 100 unrealistically fast) — DONE.** `set_streamlined`
gave speed 100 → loop_time 0 — the firmware's no-delay turbo mode. Now
loop_time = max(1, 100−speed): the top of the slider is the fastest normal
period (like 99). Test across the whole 0..100 range (never 0). Owner confirmed
the V4P lighting works correctly.
**Issue 3 (LED not preserved across pad power-off/on) — SOLVED and VERIFIED on
hardware through the daemon (2026-12-24, Vader 4 Pro fw 6.9.3.3).** Tested and disproved: a bare
full LED blob write (500 B, 50/50) and the omit-last (48/49) + `SaveFlashConfig`
80/3 scheme — the colour did not survive a power-cycle. The working sequence
confirmed by the owner on hardware: full main config 840 B unchanged (84/84
parcels, command 234) → 500 ms pause → full LED blob 500 B (50/50 parcels,
command 231). This matches the official DInput `BuildDataAndWrite`.
Implemented in `DeviceOpRunner`: for Vader 4 Pro the current main config is
read and sent through the config transport before the LED blob, then a 500 ms
pause and the full LED write; rollback repeats the same sequence. LED
constants are now 500 B (16 groups), and the config reader grows to 840 B from
the v1.3 header. V1 Basic LED (Vader 2/2Pro) and unverified models do not get
the prelude.

## 3. Remaining backlog (from the previous plan, refreshed)

### Windows (owner tests — later)
- Live audit regression checklist on Win11: profile-switch stress
  xinput↔native under game FF, hide/restore with two pads, daemon stop from
  UI/CLI, re-run `packaging/windows/smoke-test.ps1`.
- Raw Input (physical mouse, mouse→stick).
- The SmartScreen warning for unsigned binaries is accepted; code signing is not planned.
- Live verification of Sony sessions on Windows (implemented over hidapi; needs a Sony controller).
- Verify streamlined LED and the sleep-timer slider in the Windows UI
  (steady LED, power-cycle persistence and real sleep/wake are already verified).

### Linux polish
- CLI `led steady/streamlined` for V1 (CLI LED commands currently use the V2
  LED blob; V1 goes through the UI/daemon only).
- Vader 2 gyro calibration (currently an estimate of 2.0 °/s/LSB; refine).
- V1 motor-limit editing in UI/CLI (currently a raw config blob edit).
- Apex 4 / Vader 3 Pro / Sony: promote from experimental after a tester
  confirms (the owner has no devices — a community tester is needed).

### Rumble patterns
- Export/import with embedded patterns (portability between machines).
- Optional: capture a pattern from live game FF (currently a manual
  constructor, per the owner's decision).

### Multi-gamepad tech debt (phase 2, non-blocking)
- FoundDevice has no serial/uniq: two identical pads are distinguishable only
  by path; hotplug dedup by (vid,pid).
- UdevHotplug is hidraw-only: XInput/Sony are caught by ~1 s polling.
- The pad selection is not persisted across runs; profile rebinding is by
  kind only.
- Windows `find_slot` does not distinguish a foreign virtual pad;
  HidVisibility has no Drop.

### Distribution and quality
- PKGBUILD/AUR, Flatpak — later.
- Keep the safety model: no config-blob writes on unverified models; every
  change — tests + clippy `-D warnings` both targets + fmt + FIXES.txt + commit.

## 4. Suggested order

1. Owner live check of the new V2 LED range (§2.4) and the Windows regression
   (later, when ready).
2. V4P gyro signs fixed (§2.3) → owner removes manual inversions from profiles
   and live re-checks the axes.
3. Tray implemented (§2.2) → owner live checklist (X11/Wayland, Windows).
4. ~~Sleep-timer research (§2.1)~~ — implemented and hardware-verified
   (0–30 min slider / 0 = never, all values read-back, sleep/wake).
5. In parallel: pattern export/import, V1 LED CLI, V1 motor limits.
6. Then Windows: Raw Input and live Sony session verification when a controller is available.
