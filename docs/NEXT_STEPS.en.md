# FlyStation — next steps & Windows port feasibility

> Status after v0.1.1-alpha (2026-12-16). Russian version: [NEXT_STEPS.md](./NEXT_STEPS.md).

## 1. Windows port (phase 9) — yes, we can start preparing now

The architecture was designed for this from day one: the core (`flydigi-proto`,
`input-engine`, `vdev`) is OS-independent, and everything OS-specific lives behind
the PAL (`platform`). The workspace **already builds on Windows** (CI runs an
ubuntu + windows matrix); the Windows backend is an honest stub that returns
`ErrorKind::Unsupported`. So the port is "implement the Windows PAL + a Windows
daemon entry path", not a rewrite. The owner has a Windows 11 PC for live testing.

### What maps to what

| Linux mechanism | Windows replacement |
|---|---|
| uinput Xbox 360 pad / uhid Switch Pro | **ViGEmBus** (Xbox 360 / DualShock 4 virtual pad) |
| evdev keyboard/mouse injection | **SendInput** |
| hidraw read of the Flydigi vendor interface | Windows HID API (`hid.dll`/SetupAPI) or the cross-platform `hidapi` crate (already used for discovery) |
| udev unbind + root helper (hide physical pad) | **HidHide** driver (hide the physical device from games) |
| udev hotplug monitor | **WM_DEVICECHANGE** |
| Unix-socket NDJSON IPC | **Named pipe** (the IPC layer already anticipates this) |
| systemd user service / AppImage | Windows service or tray autostart + MSI/NSIS installer |

### Prerequisites on the test PC
- **ViGEmBus** driver (virtual gamepad). Signed driver; install once.
- **HidHide** driver (hide the physical Flydigi from games in virtual modes).
- A Flydigi pad in **DInput mode** (2.4G dongle `04b4:2412`) — the V1 protocol path
  that is hardware-verified on Linux. XInput mode already works natively on Windows.

### Milestones (W0–W2 done 2026-12-16, awaiting live verification)
1. **W0 — build & GUI smoke test — DONE (code)**: the workspace builds for
   `x86_64-pc-windows-msvc`; headless GUI smoke `--smoke` (mock `FLYSTATION_UI_MOCK=1`);
   CI runs tests/clippy/smoke on windows-latest. Script: `packaging/windows/smoke-test.ps1`.
2. **W1 — read the pad — DONE (code)**: the Windows daemon session reads the Flydigi
   vendor interface via hidapi (`windows-native`, pure Rust); `flydigi-proto` parsing reused;
   the live tester/monitor work over named-pipe IPC.
3. **W2 — virtual output — DONE (code)**: ViGEmBus Xbox 360 pad (ViGEmClient.dll,
   runtime-loaded) + SendInput keyboard/mouse behind the PAL traits; end-to-end remapping.
   Details: [WINDOWS.en.md](./WINDOWS.en.md).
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
8. **W7 — XInput and Switch Pro sessions on Windows** (owner-approved 2026-12-17):
   W7a XInput — DONE, hardware-verified (platform::windows::xinput + xusb_to_state +
   daemon session; probe-based identification of our own virtual pad instead of
   get_user_index); W7b Switch Pro — code ready (hidapi session: init/calibration,
   HidHide for 057e:2009, hotplug), live verification pending. Limitation: an XInput pad
   cannot be hidden by HidHide (not HID) — double input in xinput→xinput.

Risks: ViGEmBus/HidHide are third-party drivers (install friction, driver signing);
Switch Pro output on Windows needs a different approach than uhid (ViGEmBus DS4 or
a custom HID); the Flydigi config-write safety model must be re-verified on Windows
before enabling writes there (keep writes disabled until hardware-verified, as on
Linux for unverified models).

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
- Later: PKGBUILD/AUR, Flatpak; Windows installer (phase 9).
- Keep the safety model: no config-blob writes on unverified models; every change
  gets tests + clippy `-D warnings` + fmt + FIXES.txt + commit.

## Suggested order

1. Finish the current re-release (v0.1.1-alpha) — done.
2. **Windows W0–W2 — code ready (2026-12-16)**: build/GUI smoke, pad reading, ViGEmBus+SendInput
   virtual output. Next — **live verification on Windows 11** by the owner
   (`packaging/windows/smoke-test.ps1` + the checklist in [WINDOWS.en.md](./WINDOWS.en.md)).
3. In parallel, close the small Linux polish items (trigger rumble on V2, LED, gyro
   calibration) and live-verify the rumble-pattern UI.
4. Windows W3–W6 (rumble polish, HidHide, WM_DEVICECHANGE, installer).
