# FlyStation — current state and implementation plan

> Status after v0.3.0-alpha (2026-12-21) and the owner feedback batch
> (live checks 2026-12-21). Change journal: [FIXES.txt](../FIXES.txt).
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

### Functionality (all test-covered, 566 automated tests)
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

### Owner live checks 2026-12-21 (summary)
| What | Result |
|---|---|
| Multi-gamepad V2 + V4P (select/apply) | ✅ works |
| Small-movement precision | ✅ works; the >0.10 range was redesigned (see above) |
| Rumble patterns V4P / V2 | ✅ works, applies |
| Gyro on Vader 2 | ✅ works correctly |
| Overall rumble level V2 | ✅ adjustable, works |
| LED streamlined V2 | ✅ works; the speed range was shifted slower (0 → period 28 ≈ 4× slower than before, 100 → 5 instead of 0) — **needs a repeat live check** |
| V4P gyro axes (V1 DInput) | ⚠️ X/Y inverted (Z not checked); workaround: `invert_x`/`invert_y`; default-sign fix planned (§2.3) |
| Windows regression | ⏳ owner will do it later |
| Apex 4 / Vader 3 Pro / Sony | ⛔ owner has no devices — stay experimental |

## 2. Implementation plan (new from the 2026-12-21 feedback)

### 2.1. Pad idle-sleep timer (2 / 5 / 10 minutes) — research
**Owner question: can we add a pad sleep-timeout setting?**
The known Flydigi V1/V2 protocol and config layouts have **no sleep-timer
field** (auto-sleep exists in the official Flydigi app, but its mechanism is
not reverse-engineered; UI_REDESIGN_MAP lists it as "not implemented").
Putting the pad to sleep in software is impossible without a protocol command.

Research plan (needs the owner with hardware):
1. The daemon reads the pad's full config blob (`flystation-cli config show` /
   backup).
2. The owner changes the sleep setting (2/5/10 min) in the **official Flydigi
   app** (Windows/phone).
3. The daemon reads the blob again; a diff reveals the timer byte(s).
4. If found: implement `SetSleepTimeout` under the same safety model
   (backup → write → read-back → rollback), a UI selector 2/5/10 min + CLI,
   verified models only.
5. If it is not in the config — look for a command (capture the official app's
   traffic); otherwise document honestly "not supported".

### 2.2. Tray icon — plan (awaits owner confirmation)
**Owner question: a tray icon with right-click → Exit?** Yes, feasible.
iced 0.13 has no built-in tray; plan:
- The `tray-icon` crate (+ `muda` menus): Windows — native Shell_NotifyIcon;
  Linux — libappindicator3/ayatana (loaded from the host; graceful fallback
  when absent: no tray, the app works as today).
- A dedicated thread with its own message loop (Win32) / gtk iterations
  (Linux), channels to the iced app.
- Right-click menu: "Show FlyStation", "Exit" (graceful daemon stop like
  `flystation-cli stop`, then exit).
- Close-to-tray: the window close button hides the window (iced
  `window::close_requests` + `Mode::Hidden`); exit only via the tray menu
  (behavior to agree with the owner: always hide, or ask).
- Linux/Wayland caveats: needs an SNI-capable shell (KDE Plasma, waybar, etc.;
  GNOME needs the AppIndicator extension). In the AppImage the tray library
  comes from the host (like the X11/Wayland client libraries).
- Tests: menu/state logic unit-tested; live checklists Linux (X11 + Wayland
  KDE/GNOME) and Windows — owner.

### 2.3. Vader 4 Pro gyro axis signs (V1 DInput) — proposed fix
Owner report: X/Y inverted (Z not checked). Root cause in code:
`V1Model::gyro_scale()` uses SDL-inverted signs for V4P, while the Vader 2
(packed) and Switch Pro paths have hardware-confirmed signs giving
"yaw>0 → right, pitch>0 → down". Proposal: switch the V4P V1 signs to the
confirmed convention (+ parsing tests). **Important:** profiles where the
owner already compensated with `invert_x`/`invert_y` must have those cleared
after the fix (otherwise double inversion). Owner decision needed: fix the
default signs (recommended) and readiness to remove the manual inversions.

### 2.4. Live check of the new LED streamlined range (Vader 2)
The period range moved from the effective 7..0 to 28..5 (entirely inside the
historical 0..50 byte span — no unverified firmware territory). The owner
checks the feel: 0 ≈ 4× slower than the old 0, 100 significantly slower than
the old 100. If needed, tune the constants (one function + tests).

## 3. Remaining backlog (from the previous plan, refreshed)

### Windows (owner tests — later)
- Live audit regression checklist on Win11: profile-switch stress
  xinput↔native under game FF, hide/restore with two pads, daemon stop from
  UI/CLI, re-run `packaging/windows/smoke-test.ps1`.
- Raw Input (physical mouse, mouse→stick).
- Code signing (binaries unsigned → SmartScreen).
- Sony input sessions on Windows (currently Linux-only).
- Flydigi config/LED writes on Windows — enable only after hardware verification.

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
2. Owner decision on the V4P gyro signs (§2.3) → fix + clearing manual inversions.
3. Tray confirmation (§2.2) → implementation.
4. Sleep-timer research (§2.1) — config diff with the official app.
5. In parallel: pattern export/import, V1 LED CLI, V1 motor limits.
6. Then Windows: Raw Input, code signing, Sony sessions.
