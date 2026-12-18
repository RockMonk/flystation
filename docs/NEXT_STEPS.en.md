# FlyStation — next steps & Windows port feasibility

> Status after v0.1.1-alpha (2026-12-16), the Windows-port audit of 2026-12-18
> and the stage A/B/C fixes (see [FIXES.txt](../FIXES.txt) and AUDIT-2026-12-18.en.md).
> Russian version: [NEXT_STEPS.md](./NEXT_STEPS.md).

## 1. Windows port (phase 9) — done (W0–W7b)

The architecture was designed for this from day one: the core (`flydigi-proto`,
`input-engine`, `vdev`) is OS-independent, and everything OS-specific lives behind
the PAL (`platform`). The Windows PAL is implemented (hidapi `windows-native`,
ViGEmBus, SendInput, the XInput API, HidHide, named-pipe IPC, WM_DEVICECHANGE
hotplug); stages W0–W7b are hardware-verified (Windows 11, Vader 4 Pro,
2026-12-17/18). The 2026-12-18 audit is closed by the stage A/B/C fixes —
journal in FIXES.txt. Detailed status and instructions: [WINDOWS.en.md](./WINDOWS.en.md).

### What maps to what (implemented)

| Linux mechanism | Windows replacement |
|---|---|
| uinput Xbox 360 pad / uhid Switch Pro | **ViGEmBus** Xbox 360 (W2); DS4/SwitchPro output — an honest `Unsupported` |
| evdev keyboard/mouse injection | **SendInput** (`FLYSTATION_INPUT_TAG` in dwExtraInfo) |
| hidraw read of the Flydigi vendor interface | hidapi `windows-native` (hid.dll, usage page `0xFFA0`, W1) |
| udev unbind + root helper (hide physical pad) | **HidHide** driver (W4, persistent blacklist + whitelist) |
| udev hotplug monitor | **WM_DEVICECHANGE** (W5) + polling fallback |
| Unix-socket NDJSON IPC | **Named pipe** (SID-based name, DACL + server SID check) |
| systemd user service / AppImage | daemon auto-launch from the UI + Inno Setup installer / portable ZIP (W6) |

### Prerequisites on the test PC
- **ViGEmBus** driver (virtual gamepad). Signed driver; install once.
- **HidHide** driver (hide the physical Flydigi from games in virtual modes).
- A Flydigi pad in **DInput mode** (2.4G dongle `04b4:2412`) — the V1 protocol path
  that is hardware-verified on Linux. XInput mode already works natively on Windows.

### Milestones (W0–W7b done and hardware-verified)
1. **W0 — build & GUI smoke test — VERIFIED**: the workspace builds for
   `x86_64-pc-windows-msvc`; headless GUI smoke `--smoke` (mock `FLYSTATION_UI_MOCK=1`);
   CI runs tests/clippy/smoke on windows-latest. Script: `packaging/windows/smoke-test.ps1`.
2. **W1 — read the pad — VERIFIED on Windows 11 (2026-12-17)**: the Windows daemon session
   reads the Flydigi vendor interface via hidapi (`windows-native`, pure Rust); `flydigi-proto`
   parsing reused; the live tester/monitor work over named-pipe IPC.
3. **W2 — virtual output — VERIFIED on Windows 11 (2026-12-17)**: ViGEmBus Xbox 360 pad
   (ViGEmClient.dll, runtime-loaded) + SendInput keyboard/mouse behind the PAL traits;
   end-to-end remapping. Details: [WINDOWS.en.md](./WINDOWS.en.md).
4. **W3 — rumble & FF — VERIFIED on Windows 11 (2026-12-17, Vader 4 Pro)**: the base path
   (ViGEm notifications → mixer → V1 0x0F refreshed every 50 ms) confirmed on hardware; the 4
   channels are independent, game FF reaches the pad and auto-stops, pattern preview/UI work.
5. **W4 — hide physical pad — VERIFIED on Windows 11 (2026-12-17, HidHide 1.5.230)**:
   HidHide integration (persistent blacklist + daemon/CLI whitelist, native vs virtual modes);
   hiding/restore confirmed objectively (ACCESS_DENIED vs OPEN OK).
6. **W5 — hotplug + IPC — VERIFIED on Windows 11 (2026-12-17)**: named-pipe IPC and daemon
   auto-launch from the UI done (in W1); WM_DEVICECHANGE hotplug implemented and verified live
   (reconnect ~120 ms, polling fallback).
7. **W6 — packaging — DONE (2026-12-17)**: Inno Setup installer + portable ZIP
   (packaging/windows/package.ps1, build-installer.ps1, flystation.iss); ViGEmBus/HidHide
   installed when the service is absent; CI job windows-package publishes the artifacts.
   Silent install/uninstall verified locally.
8. **W7 — XInput and Switch Pro sessions on Windows — DONE, hardware-verified**
   (owner-approved 2026-12-17, verified 2026-12-17/18): W7a XInput
   (platform::windows::xinput + xusb_to_state + probe-based virtual-pad identification);
   W7b Switch Pro (hidapi session: init/calibration, HidHide for 057e:2009, hotplug;
   verified over Bluetooth). Limitation: an XInput pad cannot be hidden by HidHide
   (not HID) — double input in xinput→xinput.

Risks/limitations: ViGEmBus/HidHide are third-party drivers (install friction,
driver signing; ViGEm is archived/EOL but works on Windows 11); virtual Switch Pro
output on Windows needs a different approach than uhid (ViGEmBus DS4 or a custom
HID) — reading Switch Pro is already done (W7b); Flydigi config writes on Windows
stay disabled until hardware-verified (the same safety model as unverified models
on Linux).

## 2. Linux polish (remaining from the audit/PLAN)

- Streamlined LED mode on Vader 2; CLI `led steady/streamlined` for V1.
- Gyro calibration for Vader 2.
- Editing V1 motor limits in the UI/CLI (currently patched via raw config blob).
- **Rumble bindings on analog triggers for Vader 2**: `RT`/`LT` digital bits are
  parsed only on Vader 4 Pro; on Vader 2 an analog trigger gives no edge. Add an
  analog threshold/zone so trigger rumble bindings work on V2.
- Live hardware verification of the full rumble-pattern UI cycle and preview on
  Vader 4 Pro / Vader 2 (backend already verified).
- Apex 4 / Vader 3 Pro / Sony: promote from experimental once a tester confirms.

## 3. Rumble patterns follow-ups

- Export/import with embedded patterns (portability across machines without the
  shared library).
- Optional: capture a pattern from live game FF (the current design is a manual
  step constructor by owner decision).

## 4. Distribution & quality

- AppImage is the current format (reproducible `packaging/build-appimage.sh`).
- Windows: Inno Setup installer + portable ZIP are done (W6, `packaging/windows/`).
- Later: PKGBUILD/AUR, Flatpak.
- Keep the safety model: no config-blob writes on unverified models; every change
  gets tests + clippy `-D warnings` + fmt + FIXES.txt + commit.

## Suggested order

1. Finish the current re-release (v0.1.1-alpha) — done.
2. Windows W0–W7b — done and hardware-verified (2026-12-17/18).
3. The 2026-12-18 Windows-port audit — stage A/B/C fixes are in (FIXES.txt).
   Owner's turn: the live regression checklist on Win11 (profile-swap stress
   xinput↔native under game FF, hide/restore with two pads, stopping the daemon
   from the UI/CLI, a repeat `packaging/windows/smoke-test.ps1`) and rebuilding
   the Windows release assets; on Linux — a live Vader 4 Pro regression after
   the session-loop refactor.
4. In parallel, close the small Linux polish items (trigger rumble on V2, LED, gyro
   calibration) and live-verify the rumble-pattern UI.
5. Next on Windows: Raw Input (physical mouse, mouse→stick), code signing,
   Sony sessions.
