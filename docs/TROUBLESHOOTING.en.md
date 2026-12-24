# FlyStation Troubleshooting

> English translation of [TROUBLESHOOTING.md](./TROUBLESHOOTING.md).

## Quick state check

```bash
cargo run -p flystation-cli -- status
cargo run -p flystation-cli -- profiles
cargo run -p flystation-cli -- current-profile
```

If the binaries are already installed, the same commands are available as `flystation-cli status`, `flystation-cli profiles` and `flystation-cli current-profile`.

The status shows the daemon's pid, uptime, the connected device, frame rate and latency. If no device is connected, the daemon stays in its wait loop and will pick up the gamepad when it appears.

## The interface opens an old version or doesn't see XInput

A common cause is an old daemon process started before the rebuild. Rebuild the release and restart the service/daemon:

```bash
cargo build --release
cargo run -p flystation-cli -- status
```

For XInput mode the device must be detected as `045e:028e` (Microsoft X-Box 360 pad, xpad/evdev). In the UI such a gamepad is called "XInput Controller". If the status shows no device, check the gamepad mode and the dongle, then run `status` again.

## The profile is not applied

A profile is applied only to its own gamepad type. A Vader 4 Pro profile cannot be applied to an XInput Controller, and an XInput profile — to a Vader 4 Pro in DInput mode. A foreign profile can be opened for viewing on its pad layout and exited with the "Back" button.

**Profile created in one pad mode, but another is connected** (e.g. created in XInput mode, then the pad was switched to DInput): the `device` field is fixed at creation, so the profile becomes "for another device". Fix it by re-binding: in the foreign-profile preview press **"Привязать к подключённому (…)"** — the profile loads into the draft with the new device; if a mismatched draft is already loaded, the **"Привязать к …"** button is in the changes row next to "Save". After re-binding, save and apply. Mappings to buttons the new device lacks (e.g. M1–M4 when binding to XInput) stay in the profile inactive — the UI warns how many.

If the profile is rejected as too large, reduce the number of macro steps: the IPC request is limited by `flystation_ipc::MAX_REQUEST_BYTES`.

**After "Apply" of a profile from the list, an edit reverted to default (fixed 2026-12-20).** Previously, applying from the list did not load the profile into the editor draft, so the next edit + "Apply" applied the old draft (often default). Now applying from the list loads the profile into the draft, and edit + "Apply" modifies that very profile. The active profile is identified by its file name (stem), not the `name` field: two files with the same `name` are no longer confused, and a profile can no longer be both "active" and "view-only". If you run an older daemon without the stem field, the UI falls back to matching by name — update the daemon and UI together.

**On device connection a profile is selected automatically (2026-12-20).** The daemon activates the first compatible profile (alphabetical by file name); if none is compatible it creates and saves a basic `<device>-basic` with no remapped buttons. When the device/connection type changes, the active profile switches automatically; unsaved draft changes are preserved and a device-change warning is shown. If the basic profile does not appear in the list, press "Refresh list" and check permissions on the profiles directory.

## A macro was recorded, but the button does nothing

A macro by itself is not bound to a button: after recording you need to select it as the
button's action in mapping (`combo:<name>`), then press "Apply". Check in order:

1. In the button list, the button in question has exactly `combo:<name>`, not an empty action.
2. The profile is applied to the current device type (see above), not just saved.
3. Recording is stopped: during recording the daemon's output is muted, and presses do not
   reach games. The "Output muted (recording)" indicator in the sidebar should go out.
4. In the recording's "Recent events" there are presses visible, not just stick noise. Recordings
   made before 2026-12-11 could start with two garbage `Stick` steps due to
   rest noise — it is better to re-record them.
5. In native output mode (`output_device = "native"`, the "Прямой" chip) gamepad button assignments
   do not suppress the native action and do not reach games; for pad→pad remapping you need
   virtual output (`xinput` / `switch-pro`). On Apply the UI toasts how many
   such bindings are ignored.

A quick check without a game: assign the macro to a button, apply the profile and watch
the virtual pad's events (`/dev/input/by-id/...-event-joystick`). If presses with the recorded
pauses are visible there — the player works, the problem is in the game/output mode.

## Trigger rumble in XInput

In XInput, evdev FF_RUMBLE carries only the two main motors. So LT is mapped to the left motor, RT — to the right one: the rumble is felt in the grips, not by separate trigger motors. In the "Rumble feedback" panel this is labeled right on the LT/RT sliders.

The overall rumble level is set by the profile field `rumble_level` and the slider in "Rumble feedback". The test applies the draft level immediately; game rumble changes after "Apply".

## Lighting (LED): writes take time / do not survive a pad power-off

**An LED write over 2.4G can take ~10–20 s — that is normal.** The dongle drops
~15–20% of the config-read packets, so the daemon tops them up with repeated
requests until the whole blob assembles (backup → write → read-back). The old
"read-back mismatch" error meant the daemon gave up too early; the retry budget
is now higher and the write goes through. On a mismatch the daemon rolls the
config back to the backup (safety model), so a write cannot corrupt settings.

**A static colour on the Vader 2 is mode 0** (not 5 as on the V4P): the V1
generation's Basic LED enum is different. If the colour "pulses", update the
daemon (fix 2026-12-23) and pick the static mode.

**LED persists across pad power-off/on (Vader 4 Pro, fw 6.9.3.3).**
The write sequence follows the official DInput `BuildDataAndWrite`: first the
full 840-byte main config is read and re-sent unchanged (84/84 parcels, command
234), then a 500 ms pause, then the full 500-byte LED blob (50/50 parcels,
command 231), followed by a read-back check. The omit-last + `SaveFlashConfig`
80/3 scheme and the 49-parcel LED write did not survive a power-cycle.
Owner-confirmed on hardware 2026-12-24 through the daemon: the written colour survived a power-cycle.

## Service and logs

Service management is in the UI under "Settings": install/remove the service and start/stop the service. The unit file lives at `contrib/systemd/flystationd.service`.

Daemon logs are available in "Settings" and via the CLI:

```bash
cargo run -p flystation-cli -- logs
```

Log files are written to the FlyStation state directory (`~/.local/state/flystation/logs` or the XDG state dir). The log level is set via `RUST_LOG`.

## Double input in Steam/SDL

The physical Flydigi gamepad is hidden by udev unbinding of the game interface (`contrib/udev/70-flystation.rules`) and the `flystation-hid-switch` helper — dynamically, which is compatible with native mode. The SDL ignore hints from `contrib/environment.d/flystation.conf` apply only to Switch Pro (057e:2009): Flydigi are not in the list, otherwise a static ignore would kill native mode. After changing environment.d you need to log out and back in or restart Steam with the imported environment.

On some CachyOS kernels `HIDIOCGRAB` is unavailable for hidraw, so the grab in the daemon is best-effort, and the main hiding is done by the udev rules and the helper from `contrib/udev/` + `contrib/helper/`.

## The game doesn't see the gamepad in native mode

Output modes and their semantics:

| Output | What the game sees | Pad→pad remap | Keys/mouse | Stick processing |
|---|---|---|---|---|
| `xinput` | virtual Xbox 360 | works | works | works |
| `switch-pro` | virtual Switch Pro | works | works | works |
| `native` ("Прямой") | the physical pad as-is (its hardware DInput/XInput/Switch) | **no** | works | **no** (zones add keys on top) |

If after switching the chip to "Прямой" the output "stays XInput": the chip edits
the draft — output changes only via the Apply button. Next to the chips the UI
shows the applied output from the daemon status ("в игре: …"); a mismatch is
flagged "≠ черновик". Also note: in native mode with the pad in hardware XInput
mode the game sees a physical XInput pad — that is not a stuck virtual output.
A virtual-pad creation error (no /dev/uhid access, no ViGEmBus on Windows) is
shown in the same row and in `flystation-cli status` (`output_error`); the
daemon stays on the previous output and retries every 5 s.

1. Check that the helper is installed: `/usr/local/bin/flystation-hid-switch` and the sudoers rule (`contrib/helper` + `contrib/sudoers.d`), the daemon user in the `flystation` group. Without the helper the game interface stays unbound from hid-generic, and games don't see it (the profile's keyboard/mouse still work).
2. Check that the environment's `SDL_GAMECONTROLLER_IGNORE_DEVICES` contains no Flydigi (`0x04b4/0x2412`, `0x37d7/…`): an old version of `environment.d/flystation.conf` contained them, and SDL/Steam ignored the pad even after restarting the game. Update the config from contrib and log out and back in; the daemon logs a warning when ignore interferes with native.
3. Restart the game: an already running game may not pick up the returned device.
4. For Switch Pro the `0x057e/0x2009` entry remains in the ignore list (grab+ignore hiding) — native on Switch requires removing it manually.

## Slow window resizing

On systems with two GPUs, iced/wgpu may pick the integrated one instead of the discrete card. FlyStation sets `WGPU_POWER_PREF=high` and `ICED_PRESENT_MODE=mailbox` before starting the runtime. If the window still lags when resizing, check that the current release binary is running, and look at the UI/daemon log.
