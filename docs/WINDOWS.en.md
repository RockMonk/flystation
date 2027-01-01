# FlyStation on Windows — port status and instructions

> Stages W0–W2 implemented and verified on Windows 11 (2026-12-17); W3 (rumble/FF), W4 (HidHide), W5 (WM_DEVICECHANGE hotplug) verified on hardware; W6 (installer) built and verified locally; W7a (XInput) and W7b (Switch Pro over Bluetooth) hardware-verified. On 2027-01-01, Flydigi V1 config/LED/sleep were enabled and verified on a Vader 4 Pro, including read-back, visual LED colour, persistence after a power-cycle, and real sleep/wake; Sony sessions were implemented over hidapi but remain unverified without a physical Sony controller.
> Russian original: [WINDOWS.md](./WINDOWS.md). Overall plan: [NEXT_STEPS.en.md](./NEXT_STEPS.en.md).

## What is implemented (W0–W2)

| Stage | Content | Status |
|---|---|---|
| W0 | Workspace builds for Windows (`x86_64-pc-windows-msvc`), headless GUI smoke mode `--smoke` (mock, no window), CI runs tests+clippy+smoke on windows-latest | code ready, CI verifies |
| W1 | Daemon reads Flydigi V1 (vendor interface, usage page `0xFFA0`) via hidapi (pure-Rust `windows-native` backend), `flydigi-proto` parsing, live tester/monitor over IPC | verified on Windows 11 (2026-12-17) |
| W2 | Virtual Xbox 360 pad via **ViGEmBus**, keyboard/mouse via **SendInput** behind the PAL traits; remapping, layers, combos, gyro→mouse | verified on Windows 11 (2026-12-17) |

Also done in this cycle:
- **Named-pipe IPC** (`\\.\pipe\flystation-<user SID>`): NDJSON, one request — one response,
  timeouts and caps as on Linux. Security mirrors the Linux model: the pipe DACL grants access
  to the current user only + a fail-closed client process token SID check (the SO_PEERCRED
  analogue); the client also verifies the server's SID (guards against pipe-name squatting).
- **SingleInstance** on Windows via `LockFileEx` (the OS releases the lock when the process dies —
  a crashed daemon does not leave a stale lock file).
- **The UI launches the daemon itself** on Windows (detached: `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW`).
- **Rumble**: IPC test, patterns (ComboPlayer), game FF via ViGEm notifications → mixer →
  V1 command `0x0F` refreshed every 50 ms (Vader 2 motor auto-stop). This covers most of W3 as well.
- Shared session helpers extracted into `session_common.rs` — Linux and Windows run the same code
  (Linux behavior unchanged, 453 tests).

## Requirements on the test PC (Windows 11 x64)

1. **Rust toolchain** (stable, MSVC) — to build from source.
2. **ViGEmBus driver** — `ViGEmBus_1.22.0_x64_x86_arm64.exe` from the
   [official release](https://github.com/nefarius/ViGEmBus/releases/tag/v1.22.0) (signed).
   ⚠️ The ViGEm project is archived/EOL (September 2023), but the driver works on Windows 11;
   alternatives will be evaluated at W3+.
3. **ViGEmClient.dll** — the ViGEmBus installer does NOT install it. Options:
   - the `packaging/windows/build-vigemclient.ps1` script (needs git + CMake + VS Build Tools);
   - or the `ViGEmClient-x64` CI artifact from GitHub Actions (the `vigem-client` job, built from
     the official MIT source, pinned commit `b66d02d` of the archived master).
   Put the DLL **next to `flystationd.exe`** (or in PATH). MIT license — the license file ships alongside.
4. **The Flydigi pad in DInput mode** (2.4G dongle `04b4:2412` or USB) — the V1 protocol path
   verified on hardware in Linux. XInput mode is also read by the daemon (W7a, via the
   XInput API); Switch Pro mode is W7b (hardware-verified 2026-12-18, Bluetooth).
5. **HidHide driver** (W4, optional) — the signed installer from the
   [official release](https://github.com/nefarius/HidHide/releases) (Nefarius Software Solutions).
   Needed to hide the physical pad from games in virtual modes. Without it the daemon works
   but warns about possible double input.

## Build and run

```powershell
cargo build --workspace --release
# ViGEmClient.dll → target\release\ (see above)
target\release\flystationd.exe        # daemon (console; log in %LOCALAPPDATA%\flystation\logs)
target\release\flystation-ui.exe      # GUI, no console window; launches the daemon itself if it does not answer
target\release\flystation-cli.exe buttons   # live button tester (W1, daemon stopped)
```

The UI is built as a Windows GUI-subsystem binary (`windows_subsystem = "windows"`): no
console window when launched from a shortcut/Explorer/autostart. The daemon spawned by the
UI is also windowless (`CREATE_NO_WINDOW`); run manually from a terminal it stays a console
app (Ctrl+C, stderr log). The smoke script checks the PE subsystem (UI=2 GUI, CLI=3 console).

The UI input monitor works over IPC with the daemon running;
`flystation-cli.exe dump --decoded` decodes raw reports, `buttons` is the interactive
button check (direct hidapi access, so the daemon must be stopped).

### Stopping the daemon (graceful shutdown)

A daemon launched from the UI has no console — Ctrl+C is not available. The proper stop:
the "Stop daemon" button in the UI settings or `flystation-cli.exe stop`. Both send the IPC
`Shutdown` request (same-user only — the pipe/DACL gate): the daemon ends the session,
restores HidHide visibility, removes the virtual pads and stops the motors. After a
force-kill (Task Manager) Drop does not run — HidHide leftovers are cleaned on the next
daemon start.

Full smoke script (build + tests + GUI smoke + checklist):
```powershell
powershell -ExecutionPolicy Bypass -File packaging\windows\smoke-test.ps1
```

### Installer and portable package (W6)

```powershell
# portable ZIP (binaries + ViGEmClient.dll + profiles + README):
powershell -ExecutionPolicy Bypass -File packaging\windows\package.ps1
# Inno Setup installer (ZIP + Setup.exe; ViGEmBus/HidHide drivers are downloaded):
powershell -ExecutionPolicy Bypass -File packaging\windows\build-installer.ps1
```
Output in `target\package\`: `FlyStation-windows-x64.zip` and `FlyStation-Setup-x64.exe`.
The installer puts FlyStation in `%ProgramFiles%\FlyStation`, adds a Start-menu shortcut and
optional autostart; ViGEmBus/HidHide are installed only when the matching service is absent.
The drivers are downloaded from the official releases and SHA256-verified (pinned hashes in
build-installer.ps1); the installer version comes from the workspace Cargo.toml.
The CI job `windows-package` publishes both artifacts. The binaries are unsigned (alpha), so
a SmartScreen warning is possible.

Before an upgrade and on uninstall the installer stops FlyStation first: it kills the UI
(which would otherwise relaunch the daemon), then stops the daemon gracefully via
`flystation-cli.exe stop` (IPC Shutdown) — the daemon restores HidHide visibility and removes
the virtual pads before the files go away. Force-kill is only a fallback.
⚠️ If the daemon had been force-killed earlier (crash/Task Manager), HidHide leftovers remain
until the next daemon start; after uninstall they are cleared by uninstalling the HidHide
driver itself (or reinstalling FlyStation and stopping it gracefully). User profiles/patterns
in `%APPDATA%\flystation` are kept on uninstall.

`profiles\` in the package are **samples**: the daemon reads profiles from
`%APPDATA%\flystation\profiles` (a README.txt in the package explains this). Copy the ones
you want there — the daemon picks them up immediately. Profiles/the pattern library live at
the same user paths as on Linux (`dirs`); the TOML format is identical — profiles are portable
between OSes.

## Live verification checklist (owner)

- [x] W0: `smoke-test.ps1` passes (build, tests, GUI smoke).
- [x] W1: the UI input monitor (daemon running) or `flystation-cli.exe buttons`
      (daemon stopped) shows buttons/sticks/triggers/gyro of the connected pad;
      `info` returns model/firmware/battery (the 0xEC response).
- [x] W2: a profile with `output_device = "xinput"` - `joy.cpl`/a game sees the virtual Xbox 360
      pad and it responds; Key actions type, MouseButton clicks, gyro→mouse moves the cursor.
- [x] Rumble: the UI "Rumble response" test and a library pattern vibrate the pad; game FF reaches it.
- [x] Profile hot-swap and slots work; pad reconnect restores the session.
- [x] W4: with HidHide installed, in `xinput` mode the physical pad disappears from `joy.cpl`/games
      (only the virtual Xbox pad is visible), in `native` it is visible again; after the daemon
      stops the physical pad returns automatically.

### Live verification results (2026-12-17, Windows 11 x64, Vader 4 Pro dongle)

- W0: smoke-test.ps1 — build, 403 tests, clippy `-D warnings`, fmt, GUI smoke — all green.
- W1: discovery by usage page `0xFFA0`; `info` → Vader 4 Pro, fw 6933, battery 4, dongle;
  `dump --decoded` / `buttons` stream input.
- W2: the virtual Xbox 360 pad (ViGEmBus) is visible in `joy.cpl` and XInput (index 0 CONNECTED);
  end-to-end remap of A/B/X/Y, triggers up to 255 and both sticks confirmed via an XInput poll;
  M1→LeftShift, M3→LMB, M4→RMB; gyro→mouse moves the cursor (M1 activation).
- Rumble: IPC `rumble 200 200 --secs 2` — the owner confirmed clearly felt vibration in both motors.
- Profile hot-swap (`apply` without restarting the daemon) works.
- W3: all 4 rumble channels are independent (L/R grips, LT/RT triggers); game FF via
  `XInputSetState` reaches the pad and auto-stops; pattern preview (IPC/UI) works.
  Fixed a UI crash on window creation (present mode Mailbox → AutoVsync).
- W4: HidHide integration verified on hardware (HidHide 1.5.230). In `xinput` a non-whitelisted
  process gets ACCESS_DENIED opening the physical HID device (pad hidden) while the daemon reads
  it (whitelist); in `native` — OPEN OK (visible); profile hot-swap toggles hiding. Uses the
  persistent blacklist (the session-blacklist IOCTLs exist only in master, not 1.5.230), saving/
  restoring blacklist/active/inverse and cleaning up crash leftovers. 412 tests, clippy/fmt clean.
- W2 leftovers: GUIDE bit confirmed live (HOME → wButtons=0x0400, XInputGetStateEx); profile
  slots work (BACK+START → slot-a, BACK+RB → slot-b); pad reconnect after wake restores the
  session without restarting the daemon.
- W5: WM_DEVICECHANGE hotplug verified live — unplug/replug fires events for all 4 HID
  interfaces, the session restarts in ~120 ms (vs 1 s polling), disconnect ends the session
  immediately. 413 tests, clippy/fmt clean.
- W6: Inno Setup installer + portable ZIP built and verified locally (silent install
  /VERYSILENT → files in %ProgramFiles%\FlyStation, clean uninstall); CI job windows-package
  publishes the artifacts. ViGEmBus/HidHide are installed only when the service is absent.
- UI without a console window: `windows_subsystem = "windows"` for flystation-ui; verified
  live (Explorer-style launch → 0 new conhost, running daemon untouched). PE check in smoke.
- W7a: XInput session verified live (Vader 4 Pro, XInput mode via dongle): slot 0 read at
  ~413–425 Hz (p50=7 µs), A/B/X/Y/GUIDE/digital-LT/sticks/triggers end-to-end, the virtual
  pad mirrors input (A: 0x1000 in both slots), IPC rumble and game FF via the virtual pad
  confirmed by the owner (two vibrations). XInput↔DInput mode switching: 3 transitions in
  ~620 ms each, V1→XInput priority honored. Bug found and fixed: ViGEm get_user_index ≠
  XInput slot → session restart loop; replaced with a probe report.
- W7b: Switch Pro verified live (Vader 4 Pro in Switch mode over Bluetooth): session at
  481 Hz, init/calibration passed, all buttons + D-pad + full-scale sticks + triggers (255)
  + gyro (195°/s, IMU), the virtual pad mirrors input (all bits 0x0001–0x8000, |LX|=32735),
  HidHide objectively hid the pad (non-whitelisted open → ACCESS_DENIED), IPC rumble and
  game FF confirmed by the owner (two vibrations). 426 tests.
- Fixed as a result: `target_add`/`register_notification` order in ViGEm (INVALID_TARGET),
  the no-export DLL (`VIGEM_DYNAMIC`/`VIGEM_EXPORTS` + dumpbin guard), the Windows log path
  (`%LOCALAPPDATA%` instead of the CWD), and the `xbox360`→`xinput` typo in docs/smoke.

## W7a — XInput session (hardware-verified 2026-12-17)

In XInput mode the pad is an XUSB device (`045e:028e`), NOT HID: hidapi cannot see it.
The daemon reads it through the XInput API (`platform::windows::xinput`):

- `xinput1_4.dll` loaded at runtime (fallback `xinput1_3.dll`/`xinput9_1_0.dll`);
  `XInputGetStateEx` (ordinal 100) is preferred — only it reports the GUIDE bit.
- Slot scan 0–3 (`XInputGetCapabilities`, subtype GAMEPAD). The daemon's own virtual
  ViGEm pad is identified by a **probe report** (distinctive stick values, no buttons,
  sent right after pad creation): whichever slot mirrors it is the virtual one.
  ⚠️ `vigem_target_x360_get_user_index` is NOT usable for this: it returns the
  bus-internal index (0 for the first target), not the XInput slot — with a physical
  pad in slot 0 the virtual one lands in slot 1 while get_user_index says 0 (verified
  live). If the probe matches the input slot (reconnect race), the session restarts.
- Conversion `XINPUT_GAMEPAD → DeviceState` is the pure `platform::xusb::xusb_to_state`
  (Y axes inverted back, D-pad→hat+digital bits, digital LT/RT at >=128 like Linux).
- Output is the same engine/profiles: ViGEm/SendInput; rumble via `XInputSetState`
  (2 motors, trigger channels fold into the main ones), game FF from the virtual pad.
- Disconnect is detected via `ERROR_DEVICE_NOT_CONNECTED` (1167) / `ERROR_BAD_ARGUMENTS`
  (160 for a non-existent slot) — the session ends immediately, no 3 s stall timeout.
- ⚠️ There is no stall detection for a "hung but connected" device: the XInput packet
  number does not change while the controller is idle, so a hang is indistinguishable
  from idling. The session ends only on `ERROR_DEVICE_NOT_CONNECTED` (HID sessions
  have a stall timeout).
- ⚠️ `find_slot(None)` takes the first connected GAMEPAD slot: with no physical Flydigi
  present but a foreign virtual pad in the system (Steam Input/DS4Windows), the session
  may open on it. The daemon's own virtual pad is excluded (it does not exist between
  sessions); foreign ones are not.
- Session priority: Flydigi V1 (DInput) → XInput. No device info/config (XInput carries
  none), no HidHide (XInput is not HID), no host-polling decimation.

⚠️ **Limitation**: HidHide hides HID devices only. An XInput pad cannot be hidden — in
xinput→xinput mode the game sees BOTH the physical and the virtual pad (double input).
Native mode and keyboard/mouse output are unaffected.

## W7b — Switch Pro session (hardware-verified 2026-12-18)

In Switch mode the pad emulates a Nintendo Switch Pro Controller (`057e:2009`, HID).
The daemon reads it via hidapi (session priority: Flydigi V1 → Switch Pro → XInput,
same as Linux):

- Initialization mirrors the Linux sequence: USB handshake/baud/no-timeout (skipped on
  Bluetooth — no `0x81` reply), vibration and IMU enabled, player LED, stick calibration
  from SPI (user over factory), report mode `0x30` (standard full report with IMU).
- Input is `switch::parse_input_calibrated` (calibrated sticks, gyro/accel from IMU):
  gyro→mouse works through the engine.
- Rumble is HD-rumble report `0x10` with the packet counter, refreshed every 50 ms
  (the motors auto-stop, Linux parity); game FF from the virtual pad.
- HidHide hides `HID\VID_057E&PID_2009` in virtual modes (HidHideManager generalized
  for the Flydigi/Switch families; crash-leftover cleanup covers both).
- WM_DEVICECHANGE hotplug extended to `057e:2009` — instant disconnect.
- Flydigi config/LED operations are rejected: the Switch Pro has no Flydigi config. They are enabled for Flydigi V1 (see limitations below).

## Known W1–W4 limitations

- **HidHide integrated and verified (W4)**: hiding the physical pad in virtual modes works with
  HidHide installed (see requirements). Without the driver the daemon warns and keeps working —
  games may see BOTH the physical DInput pad AND the virtual Xbox pad (double input). Uses the
  persistent blacklist, restored on native/graceful exit. ⚠️ On a force-kill (TerminateProcess)
  Drop does not run — the pad stays hidden until the next daemon start, which cleans Flydigi
  leftovers from the blacklist.
- **Flydigi V1 config/LED/sleep are enabled on Windows** with the same safety model as Linux
  (backup, intent journal, read-back, rollback on mismatch). Verified on a Vader 4 Pro on
  2027-01-01: 500-byte LED blob and 840-byte main config reads, LED steady `#00FF00` at
  brightness 80 with read-back, and sleep-timer read plus 5 → 6 → 5 minute writes with
  read-back. The owner visually confirmed steady green lighting and that the colour
  survived turning the pad off and on. Real sleep was also verified: with a 1-minute
  timer the pad disconnected after inactivity, reconnected after waking, retained the
  1-minute value, and was then restored to 5 minutes.
- **The physical mouse is not read** (Raw Input not ported): mouse→stick is skipped.
- **SendInput and UIPI**: keyboard/mouse injection into windows of elevated processes
  (run as administrator) is silently blocked by Windows unless FlyStation runs with the
  same privileges. Every injection is tagged with `FLYSTATION_INPUT_TAG` (`0x464C5953`,
  "FLYS") in dwExtraInfo — for future Raw Input filtering of our own input.
- **XInput: no stall detection** (a "hung but connected" pad is indistinguishable from
  idle — the packet number does not change); `find_slot` may pick a foreign virtual pad
  (Steam Input/DS4Windows). Details in the W7a section.
- **Sony sessions are implemented on Windows but not hardware-verified.** DualShock 4,
  DualSense and DualSense Edge are read via hidapi (USB/Bluetooth, CRC32 for Bluetooth),
  listed as devices, hidden through HidHide in virtual modes, and sent classic-rumble
  output reports. The owner has no Sony controller, so the status remains experimental
  until a live check. XInput (W7a) and Switch Pro (W7b) are hardware-verified. On Windows
  the Flydigi V1 family (Vader 4 Pro, Vader 2/2 Pro and compatibles via dongle/USB),
  XInput pads, Switch Pro controllers (incl. Bluetooth) and Sony controllers are read.
- **M1–M4/C/Z/CAPTURE buttons** are not representable in the Xbox 360 report — map them to keys/mouse.
  GUIDE is sent via the ViGEm extension bit (0x0400) — verified on hardware (2026-12-17):
  the HOME button yields wButtons=0x0400 in XInputGetStateEx.
- **Hotplug — WM_DEVICECHANGE (W5)**: instant pad connect/disconnect events (message-only
  window + RegisterDeviceNotification for HID interfaces); polling remains a fallback.
- Other virtual pad standards (XboxOne/DS4/SwitchPro) return an honest `Unsupported` error.

## Architecture (what maps to what)

| Linux | Windows |
|---|---|
| hidraw read of the vendor interface | hidapi `windows-native` (hid.dll, pure Rust) |
| hidraw read of Switch Pro + init | hidapi + the same sequence (W7b) |
| evdev read of Sony (hid-playstation) | hidapi + DS4/DualSense HID report parsing (experimental) |
| evdev read of the XInput pad (xpad) | XInput API (xinput1_4.dll, W7a) |
| uinput Xbox 360 pad | ViGEmBus via ViGEmClient.dll (runtime LoadLibrary, libloading) |
| evdev keyboard/mouse | SendInput (evdev→VK table: `platform::win_keymap`) |
| udev unbind (pad hiding) | HidHide (W4), requires the installed driver |
| udev hotplug | WM_DEVICECHANGE (W5) + polling fallback |
| Unix-socket IPC | named pipe (`flystation_ipc::pipe`) |
| systemd user service | daemon auto-launch from the UI; Inno Setup installer (W6) |

The `DeviceState → XUSB_REPORT` conversion is the pure `platform::xusb` module (unit-tested on any
OS): Y axes inverted (evdev down → XInput up), D-pad from hat + digital bits, analog triggers with
a digital fallback. ViGEmClient is not thread-safe — all calls are serialized by the client mutex;
FF notifications land in an `Arc<Mutex<Option<RumbleCommand>>>` and are taken by `poll_ff`.

## Next (after W7)

W7a/W7b are hardware-verified; Flydigi V1 config/LED/sleep are enabled and
read-back-verified. Next — Raw Input (physical mouse, mouse→stick) and a live Sony
session check when a Sony controller is available. The SmartScreen warning for unsigned
binaries is accepted as the working state. See [NEXT_STEPS.en.md](./NEXT_STEPS.en.md).
