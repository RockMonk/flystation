> English translation of [DEVICE_SUPPORT_RESEARCH.md](./DEVICE_SUPPORT_RESEARCH.md).

# Third-party gamepad support: research

Date: 2026-12-11. Status: **research only**, no code was changed.

The goal is to understand which popular gamepads can be added to FlyStation,
what open protocols/reference implementations exist for them, and how realistic
it is to implement support without having the physical device on hand.

---

## 1. Summary

1. **On Linux, most of the work is already done by the kernel.** For Sony DualShock 4 /
   DualSense, Xbox, 8BitDo, and GameSir in their standard modes, the kernel creates
   regular evdev devices. For basic remapping (buttons, sticks, triggers, rumble),
   reading evdev is enough — no need to parse the manufacturer's HID reports.
2. **The most valuable first step is not a "DualSense driver" but a generic evdev backend**
   with axis normalization and per-pad-type configuration. A single such backend
   covers Sony, Xbox, 8BitDo, and GameSir in their standard modes all at once.
3. **Sony is the easiest and most popular candidate.** The canonical `hid-playstation`
   driver in the Linux kernel was written with Sony's involvement, is open (GPL-2.0+),
   and itself parses USB/Bluetooth reports, calibration, touchpad, gyro, LED, and
   battery. All that's left for us is the evdev adapter.
4. **Flydigi V1 (Apex 4, Vader 3 Pro) is the second-best payoff.** Same VID/PID
   `04b4:2412`, same 32-byte input report and `0xEC` command as the Vader 4 Pro.
   The current parser most likely already reads their input; what's missing is
   model identification, per-model capabilities, and UI labels.
5. **8BitDo and GameSir in XInput mode probably already work** through the current
   XInput backend (`045e:028e`), but without the extra buttons and labeled
   "XInput Controller". This is a matter of auto-detection and documentation,
   not a new protocol.
6. **Without hardware, 70–80% of the code can be written and synthetically tested,**
   but the "supported" status cannot be assigned without at least one live tester.
   This especially applies to Flydigi V1/V2 and the 8BitDo/GameSir vendor modes.

---

## 2. What the project already has

| Component | Current state |
|---|---|
| Flydigi V1 input | `flydigi-proto::v1`, vendor HID `04b4:2412`, interface `0xFFA0` |
| XInput input | `flydigi-proto::xinput` + `platform::linux::XInputPad`, only `045e:028e` |
| Switch Pro input | `flydigi-proto::switch` + hidraw session, `057e:2009` |
| State model | `DeviceState` + `Buttons` (A/B/X/Y, M1–M4, C/Z, LT/RT, gyro) |
| Profiles | `device = "vader4pro" / "xinput" / "switch-pro"` |
| Output | virtual Xbox 360 pad (uinput) or Switch Pro (uhid), `native` |
| UI | button labels depend on `device_kind` |

Limitations that matter for expansion:

- `find_xinput_path()` hard-codes a check for `045e:028e`, so DualSense,
  DualShock 4, and Xbox One/Series don't get picked up there.
- `XInputState` assumes the Vader 4 Pro xpad ranges: sticks
  `-32768..32767`, triggers `0..255`. On Sony, sticks and triggers arrive
  as `0..255` (center 128), so normalization via `AbsInfo` is needed.
- In `XInputState` the face buttons are deliberately swapped: on the Vader 4 Pro
  in XInput, the physical X produces `BTN_NORTH` and the physical Y produces
  `BTN_WEST`. For standard evdev (Sony, 8BitDo) the mapping is the usual one:
  `BTN_WEST = X`, `BTN_NORTH = Y`. The XInput mapping cannot be reused.
- `device_kind` is a flat string; new models will require new values
  and branches in the profiles/UI.

---

## 3. How "open" the protocols are

| Family | Status | What can be used |
|---|---|---|
| **Sony DS4 / DualSense** | No official PDF spec, but there is a canonical open kernel driver from Sony (`hid-playstation`, GPL-2.0+, mainline since Linux 5.12) and open SDL implementations (zlib) | `hid-playstation.c`, `SDL_hidapi_ps4.c`, `SDL_hidapi_ps5.c` |
| **Flydigi V1** | Community reverse engineering; the protocol is documented | `openflydigi` (CC0), `flydigictl` (GPL-3), `flydigi-apex4-linux` (MIT), SDL `SDL_hidapi_flydigi.c` |
| **Flydigi V2** | Same, new generation; has acquire/heartbeat and unnumbered reports | `openflydigi`, SDL `SDL_hidapi_flydigi.c` |
| **8BitDo** | No official protocol; XInput/Switch modes are standard, the vendor mode is reverse-engineered in SDL | `SDL_hidapi_8bitdo.c` (zlib), `SDL_joystick.c` |
| **GameSir** | No official protocol; older models are usually XInput, the 8K models are reverse-engineered in SDL | `SDL_hidapi_gamesir.c` (zlib) |
| **Xbox** | XInput/XUSB is a public standard; Linux `xpad` | `xpad`, `hid-ids.h` |
| **Switch Pro** | Already supported; the protocol is documented by the community | `dekuNukem/Nintendo_Switch_Reverse_Engineering` |

Practical takeaway: Sony and Flydigi are "open" enough to write code against;
for 8BitDo/GameSir it's not the spec that's open but the implementation in SDL.
That's enough for the basic modes, but not for vendor features.

---

## 4. Candidates

### 4.1 Sony

| Model | VID:PID | How the kernel exposes input | What needs to be added | Difficulty |
|---|---|---|---|---|
| DualSense | `054c:0ce6` | `hid-playstation` → evdev gamepad + Motion Sensors + Touchpad; FF_RUMBLE, LED, battery | Sony evdev adapter, 0..255 normalization, `dualsense` profile, Cross/Circle/Square/Triangle labels, rumble; gyro/touchpad/LED as a second phase | low–medium |
| DualSense Edge | `054c:0df2` | same + `BTN_TRIGGER_HAPPY1..4` for the paddles | same + mapping the paddles to M1–M4 | low–medium |
| DualShock 4 | `054c:05c4`, `054c:09cc`, dongle `054c:0ba0` | `hid-playstation` → evdev; FF_RUMBLE, lightbar | same backend, `dualshock4` profile, labels | low |
| DualShock 3 | `054c:0268` | `hid-sony` → evdev | old standard; low priority | low, but the model is outdated |

Key point: **the DualSense adaptive triggers are not exposed by mainline
`hid-playstation`**. They require a separate raw-HID output/feature protocol.
But they aren't needed for remapping: games see our virtual Xbox pad anyway.
The LED and battery are available via sysfs (LED class / power_supply), rumble
via FF on evdev.

### 4.2 Flydigi

| Model | VID:PID | Device type (0xEC) | What's needed | Difficulty |
|---|---|---|---|---|
| Apex 4 | `04b4:2412` | 84 | model identification, per-model buttons/gyro scales, labels | low–medium |
| Vader 3 Pro | `04b4:2412` | 80/81 | same; the project's config code was already written against the Vader 3 Pro | low |
| Vader 2 / 2 Pro | `04b4:2412` | 20/21/23, 22 | same, but older | low |
| Apex 3 | `04b4:2412` | 24/26/29 | same | low–medium |
| Apex 2 | `04b4:2412` | 19 | same | low |
| Direwolf 3/4 | probably `04b4:2412` | not distinguished in SDL | needs verification; probably V1 framing | medium |
| Apex 5 | `37d7:2501` | 128/129/133/134 | V2: new framing, acquire/heartbeat, unnumbered reports | high |
| Apex 6 / 6 Pro | `37d7:2502` | 149/150/152 | V2 | high |
| Vader 5 Pro | `37d7:2401` | 130 | V2; SDL uses unnumbered reports | high |

V1 already has a common protocol: report id `0x04` (input), `0x05` (command),
`0xEC` (device info), a 32-byte input report. The current Vader 4 Pro parser
matches SDL. So the Apex 4 and Vader 3 Pro are primarily **model metadata**,
not a new driver.

V2 needs a separate protocol module: `5A A5` framing, acquire/heartbeat
commands, minimum firmware, different button maps and scales. That's
full-blown new support, not "just add a PID".

### 4.3 8BitDo

| Model | Modes and VID:PID | What it means | Difficulty |
|---|---|---|---|
| Pro 2 | XInput `045e:028e`; DInput `2dc8:6003/6006`; Switch often `057e:2009` | In XInput/Switch the current backends probably already see the pad; DInput uses vendor reports | XInput — low; DInput — medium |
| Ultimate 2C | XInput `045e:028e`; DInput `2dc8:301b/301c/301d` | Same; per SDL, the 2C has no gyro/rumble in DInput | low/medium |
| Ultimate 3 | DInput `2dc8:202f` (+ XInput/Switch modes) | SDL supports the enhanced report, gyro, rumble | medium |
| Pro 3 | DInput `2dc8:6009` | Similar to the Pro 2 | medium |
| SN30 Pro / SF30 Pro | `2dc8:6000/6001/6100/6101` | Older, but the protocol exists in SDL | medium |

An 8BitDo in XInput mode is an ordinary Xbox 360 pad, so the current
`XInputPad` should work. The main gaps: automatic model identification,
UI labels, and the extra buttons (L4/R4, paddles) that don't exist
in XInput mode.

### 4.4 GameSir

| Model | VID:PID | What's needed | Difficulty |
|---|---|---|---|
| G7 Pro 8K | `3537:10b8` (8K/vendor), usually `045e:028e` in XInput | XInput already works; vendor 8K — 64-byte reports, gyro, LED, extra buttons | XInput — low; vendor — medium–high |
| Tarantula 8K | `3537:103c` | Same; SDL requires firmware > 553 | medium–high |
| T4 Kaleid / Cyclone etc. | usually `045e:028e` in XInput | Most likely already works as an Xbox pad | low |

GameSir is the most "niche" on the list: highly popular in esports, but there
is no open protocol, and the vendor mode is documented only in SDL and only
for the two 8K models.

### 4.5 Xbox (bonus)

| Model | VID:PID | What's needed | Difficulty |
|---|---|---|---|
| Xbox One / Series | `045e:0b12`, `0b13`, `0b20`, etc. | Extend `find_xinput_path` or move to generic evdev | low |

Xbox controllers are the most popular on PC. If we build a generic evdev
backend, they come almost for free. That's a logical side effect, even if
it wasn't what the user asked for.

---

## 5. Recommended order

### Step 1. Generic evdev backend + Sony DualShock 4 / DualSense

Why first:

- One codebase for the two most popular "non-Xbox" pads.
- The kernel already handles USB/Bluetooth, CRC, calibration, touchpad, gyro.
- Can be tested without hardware via uinput: create a virtual evdev pad
  with VID/PID `054c:0ce6` and the same capabilities, feed events, and verify
  the whole path through to the virtual Xbox pad.
- Covers the foundation for Xbox One/Series and standard-mode 8BitDo/GameSir.

Effort: ~5–8 days for input/rumble/profiles/UI; +2–3 days for gyro;
+2 days for LED/battery. Risk low–medium.

### Step 2. Flydigi V1: Apex 4 + Vader 3 Pro

Why:

- Same `04b4:2412`, same framing, the current parser is already almost suitable.
- The Apex 4 and Vader 3 Pro are the most popular older Flydigi models.
- Adding them means identifying `device_type`, per-model capabilities,
  button labels, and careful handling of the config blob.

Effort: ~2–4 days per model if the input really matches.
Risk medium: without hardware, the extra-button map and gyro scales
can't be confirmed.

### Step 3. 8BitDo / GameSir in standard modes

Why:

- In XInput mode they already present themselves as `045e:028e`; the current
  backend should work.
- Needed: auto-detection by name/VID/PID, a correct UI label, documentation
  on "which mode to connect in", a list of limitations.
- DInput/vendor modes — separately, and only if testers are available.

Effort: ~1–2 days for auto-detection and documentation; DInput — 4–6 days;
GameSir 8K vendor — 5–8 days.

### Step 4. Flydigi V2 (Apex 5/6, Vader 5 Pro)

Why later:

- New protocol, acquire/heartbeat, unnumbered reports, different maps.
- Without hardware there's a high risk of wrong commands and, worse, failed
  config writes to the device.
- SDL and openflydigi provide a good base, but this is already full-blown
  new support, not an extension of V1.

Effort: ~8–12 days. Risk high.

### 5.1 What exactly to change in the code

| Location | Change |
|---|---|
| `crates/flydigi-proto/src/discovery.rs` | Device classification: Sony, generic evdev, 8BitDo/GameSir in standard modes; don't treat every `04b4:2412` as "Vader 4 Pro" |
| `crates/platform/src/linux.rs` | `GenericEvdevPad` (`AbsInfo` normalization, FF_RUMBLE), `SonyPad` (gamepad + Motion Sensors + Touchpad), node selection by capabilities/name, excluding our own virtual pad `0xfeed:0x0001` |
| `crates/flystationd/src/main.rs` | Generalize `run_xinput_session_inner` into an evdev session; new `device_kind` values; hotplug of multiple nodes |
| `crates/input-engine/src/profile.rs` | New `device` values: `dualsense`, `dualshock4`, `generic`; mapping in `connected_kind_of`, `default_device_for_connected_kind`, `device_label` |
| `crates/flystation-ui/src/pages/layout.rs` | Button labels for Sony (Cross/Circle/Square/Triangle) and generic pads; capability-driven hiding of unavailable buttons |
| `crates/flydigi-proto/src/v1.rs` | Per-model `device_type` → model, buttons, gyro/accel scales; don't change the common 32-byte parser without tests |
| `crates/flystation-ui/src/pages/analog.rs` | Pad layout diagram for new models (which sticks/triggers/buttons actually exist) |
| tests | uinput replay for evdev, synthetic reports for HID, profile/UI-label checks |

### 5.2 Effort estimate

Estimate for a single developer, excluding time spent waiting for testers:

| Work | Days | What's needed for "verified" status |
|---|---:|---|
| Generic evdev: input, normalization, rumble, profiles, UI | 5–8 | DS4 or DualSense |
| Sony: gyro + accelerometer | 2–3 | DS4 or DualSense |
| Sony: LED and battery via sysfs | 1–2 | DS4 or DualSense |
| Flydigi V1: model identification and metadata (Apex 4, V3P) | 2–4 | Apex 4 / Vader 3 Pro |
| 8BitDo/GameSir XInput: auto-detection and documentation | 1–2 | any from the list |
| 8BitDo DInput: parser and extra buttons | 4–6 | Pro 2 / Ultimate 2C |
| GameSir 8K vendor | 5–8 | G7 Pro 8K / Tarantula 8K |
| Flydigi V2: full backend | 8–12 | Apex 5/6 or Vader 5 Pro |

These are optimistic estimates: they assume the protocol and the evdev path
match the reference. Real hardware testing almost always adds 1–3 days
for firmware quirks.

---

## 6. Difficulty without a physical device

| Family | What can be done without hardware | What can't be verified | Overall confidence |
|---|---|---|---|
| Sony DS4 / DualSense | evdev adapter, normalization, profiles, UI, uinput tests | BT connection, calibration, touchpad/gyro behavior, LED | 70–80% |
| Flydigi V1 (Apex 4, V3P) | device_type identification, parser, synthetic reports | extra-button maps, gyro scales, config blob | 60–70% |
| 8BitDo / GameSir XInput | nothing or almost nothing: the current backend | only a real check that the pad is detected | 85–90% |
| 8BitDo DInput | parser based on SDL, synthetic reports | mode switching, firmwares, extra buttons | 50–60% |
| GameSir vendor 8K | parser based on SDL | firmware, 8K mode, gyro, LED | 40–50% |
| Flydigi V2 | protocol based on openflydigi/SDL | acquire/heartbeat, firmware, config writing | 40–50% |

Rule of thumb: **the code can be written, but the "supported" status cannot**.
Three levels are needed in the documentation/UI:

1. `experimental` — code exists, tested only synthetically;
2. `community-tested` — there is a report from at least one owner;
3. `verified` — tested on a live unit (USB/BT, buttons, rumble).

---

## 7. How to test without hardware

1. **Synthetic reports.** For HID protocols — packet fixtures from SDL,
   openflydigi, flydigictl. For evdev — `(type, code, value)` sequences.
   Unit tests for parsers and normalization.
2. **uinput replay.** Create a virtual evdev pad with the required VID/PID and
   capabilities, feed a recorded event stream, and check that the daemon
   emits the expected button presses/axes on the virtual pad. This is already
   used in the project for virtual devices.
3. **Recorded traces.** Add `tests/fixtures/<model>/*.events` or
   `*.bin` and run them in CI. For parsers — proptest/fuzzing on short
   and corrupted packets.
4. **Diagnostics for testers.** Add `flystation-cli devices --dump`
   (VID/PID, name, HID descriptor, evdev capabilities, 5–10 raw reports)
   and `--capture` for recording a session. This greatly simplifies remote
   verification.
5. **Compatibility matrix.** One tester per model; report: USB/BT, mode,
   firmware, what works, what doesn't. Don't raise the status without this.

What synthetic testing cannot replace: kernel driver binding, firmware
behavior, BT pairing/reconnection, calibration data, grab, LED/rumble
timing, hotplug.

---

## 8. Technical notes: Sony evdev

With `hid-playstation`, a typical DualSense/DualShock 4 creates three
evdev nodes:

- gamepad: buttons, sticks, triggers, FF_RUMBLE;
- `... Motion Sensors`: gyro (`ABS_RX/RY/RZ`) and accelerometer (`ABS_X/Y/Z`);
- `... Touchpad`: multitouch and `BTN_LEFT` click.

Gamepad mapping (standard evdev, not the xpad quirk):

| evdev | Meaning |
|---|---|
| `BTN_SOUTH` | Cross / A |
| `BTN_EAST` | Circle / B |
| `BTN_WEST` | Square / X |
| `BTN_NORTH` | Triangle / Y |
| `BTN_TL` / `BTN_TR` | L1 / R1 |
| `BTN_TL2` / `BTN_TR2` | L2 / R2 (digital) |
| `BTN_SELECT` | Create / Share |
| `BTN_START` | Options |
| `BTN_MODE` | PS |
| `BTN_THUMBL` / `BTN_THUMBR` | L3 / R3 |
| `ABS_X/Y`, `ABS_RX/RY` | sticks, **0..255, center 128** |
| `ABS_Z/RZ` | triggers, **0..255** |
| `ABS_HAT0X/Y` | D-pad, -1..1 |
| `BTN_TRIGGER_HAPPY1..4` | DualSense Edge paddles |

Important: do not reuse `XInputState` as is. There the sticks are already
`-32768..32767`, and the face buttons are swapped for the Vader 4 Pro xpad
quirk. Sony needs a separate mapping + normalization via `AbsInfo`.

Gyro: `hid-playstation` provides calibrated values in units of 1/1024 °/s,
the accelerometer in 1/8192 g. For `DeviceState.gyro` you need to divide
by 1024 (and change signs/axis order if necessary — verify on a live
device). For remapping, the touchpad can be reduced to a `BTN_LEFT` click;
full coordinates are a separate task.

Rumble: FF_RUMBLE on the gamepad evdev; the current `XInputPad` code is
almost reusable. LED: the `...:rgb:indicator` LED class in sysfs. Battery:
`/sys/class/power_supply/ps-controller-battery-*`.

Limitation: the DualSense adaptive triggers are not exposed in mainline.
They need raw-HID output; not required for basic remapping.

---

## 9. Technical notes: Flydigi V1

Common protocol for the Apex 2/3/4, Vader 2/2 Pro/3/3 Pro/4 Pro:

- VID/PID `04b4:2412`, vendor interface usage page `0xFFA0`;
- input report `0x04`, command report `0x05`, device info `0xEC`;
- 32-byte input report, the button map matches SDL;
- device type in the `0xEC` response: 19 Apex 2; 24/26/29 Apex 3; 84 Apex 4;
  20/21/23 Vader 2; 22 Vader 2 Pro; 28 Vader 3; 80/81 Vader 3 Pro;
  85/91/105 Vader 4 Pro.

What probably already works: reading buttons/sticks/triggers, the device info
command. What's needed: identify the model by `device_type`, enable/disable
the extra buttons (C/Z, L/M/RM), select the gyro scales, update the UI labels,
and not break the config blob.

Sensor scales per SDL (a reference point, needs verification on a live unit):

| Models | Accel | Gyro (full scale) |
|---|---|---|
| Vader 3 Pro, Vader 4 Pro | `1/256 g` per LSB | ±72000 / ±72000 / ±1200 °/s |
| Apex 4 | `1/800 g` per LSB | ±12750 / ±12750 / ±3500 °/s |
| Apex 5/6, Vader 5 Pro | `1/4096 g` per LSB | ±2000 °/s on all axes |

The current `v1.rs` hard-codes the Vader 4 Pro scales (`72000/1200`,
`1/256`). For the Apex 4/Vader 3 Pro they must be moved into a per-model
config, otherwise gyro→mouse will be off by a large factor.

Config blob: the Vader 3 Pro has version 0.2, the Vader 4 Pro has 1.3; the
project already supports both majors. For the Apex 4, config writes should
only be done after a read-back and with caution — this cannot be verified
without hardware.

Addendum from a live Vader 2 (DeviceType 20, 2026-12-13):

- **Gyro**: the V4P-map fields (accel 11–16, gyro 26/18/29) are dead on the
  V2 (zeros/constants in all modes). The live axes are two 12-bit signed
  values in bytes 4–6: yaw = `byte4 | (byte5&0xF)<<8`, pitch =
  `(byte5>>4) | byte6<<4` (the same packing as the 12-bit yaw copy on the
  Apex 4). They are active both in normal mode and in gyro-mouse; a
  directional check by correlation with the pad's own mouse REL_X/REL_Y
  gave 1.00 on both axes. Accel and roll are absent. The scale was taken as
  an estimate of 2.0 °/s per LSB (no calibration was performed).
- **V1-generation config (version 0.1)**: profile name 12 bytes GBK
  («我的默认配置»), then Basic LED (10 bytes, as in V2), KeyMapping
  32×1 byte, JoyMapping 2×5 bytes, reserved 66..76, Motion 7 bytes,
  motor level, lunpan, macros. The layout comes from decompiled
  Space Station 1.0.5.6 (`ApexSpace.ConfigUtils`) + a live dump;
  flydigictl rejects this format ("can't parse config V1"); the V2 has no
  separate LED blob (229) — the lighting lives in Basic LED.
- **Reading the config over the 2.4G dongle on the V2 loses ~15% of packets
  in every transfer of the 235-byte blob** (isolated single-packet losses
  are rare): flydigictl's sequential reception never completes there. Our
  reader accepts packets in any order and completes the blob from
  retransmissions; retries are counted only when there is no progress
  (its own counter in `DeviceOpRunner`).

---

## 10. Technical notes: 8BitDo and GameSir

8BitDo:

- XInput mode: `045e:028e`, an ordinary Xbox 360 pad. The current backend
  should work, including rumble.
- Switch mode: often `057e:2009`; the current Switch backend may see the pad,
  but compatibility with a specific firmware is not guaranteed.
- DInput/vendor: `2dc8:xxxx`, reports 0x04/0x30, gyro and extra buttons.
  The reference is `SDL_hidapi_8bitdo.c`. There is no official spec.
- Do not switch modes automatically: the user does that with buttons on the
  pad. We can only detect the current mode by VID/PID.

GameSir:

- XInput mode: usually `045e:028e`, the current backend.
- 8K/vendor: `3537:10b8` (G7 Pro 8K), `3537:103c` (Tarantula 8K).
  SDL uses 64-byte reports, header `A1 C8`, gyro, LED, extra buttons
  L4–L8/R4–R8. The Tarantula requires firmware > 553.
- There is no official spec; all that exists is the SDL driver. Without
  hardware this is risky, especially LED/rumble.

---

## 11. Risks

1. **Clones and PID variants.** The same product can have different
   VID/PIDs over USB/BT/dongle and different firmwares. Support cannot be
   built on a single PID alone.
2. **Multiple evdev nodes.** Sony has three; it's easy to open the wrong
   node or grab the touchpad instead of the gamepad. Selection by
   capabilities and name is needed.
3. **Our own virtual pad.** Generic detection must exclude `0xfeed:0x0001`
   and our other devices, otherwise the daemon will grab itself.
4. **Grab and Steam.** An evdev grab hides the pad from games but conflicts
   with Steam Input/SDL. Ignore-hints/udev are needed, as already done for
   V1/Switch.
5. **Axis normalization.** Different ranges (`0..255`, `-32768..32767`,
   `0..65535`) and centers. An error causes stick drift or dead zones.
6. **User expectations.** "DualSense support" often means adaptive triggers
   and gyro in Steam. Basic remapping through a virtual Xbox pad does not
   provide that; we must state explicitly what is supported.
7. **License compatibility.** Since 2026-12-13 (stage D) the project is
   under MIT (previously GPL-3.0+): `hid-playstation` is GPL-2.0-or-later,
   SDL is zlib, openflydigi is CC0. Directly copying GPL-2.0-only code into
   an MIT project is not acceptable; better to implement from documentation.
8. **Config write safety.** For Flydigi V2 and new models, read-back/rollback
   is mandatory, as in the current safety model.

---

## 12. Final recommendation

Add them in this order:

1. **Sony DualSense** (`054c:0ce6`) — the most popular modern pad, the
   smallest amount of code thanks to `hid-playstation`.
2. **Sony DualShock 4** (`054c:05c4/09cc`) — almost free after DualSense,
   a huge installed base.
3. **Flydigi Apex 4** (`04b4:2412`, device type 84) — the same V1 protocol,
   a popular model, little code.
4. **Flydigi Vader 3 Pro** (`04b4:2412`, device type 80/81) — the same, and
   the project's config code was already written against this model.
5. **8BitDo Pro 2 / Ultimate 2C in XInput mode** — probably already works;
   needs auto-detection, labels, and documentation. DInput — later.
6. **GameSir G7 Pro in XInput mode** — likewise; vendor 8K — only if a
   tester is available.

Do not start with Flydigi V2 and the GameSir 8K vendor mode: these are the
most expensive and riskiest directions, and without a live device they will
produce more unknowns than benefit.

---

## 13. Sources

- Linux `hid-playstation` (Sony, GPL-2.0+):
  <https://github.com/torvalds/linux/blob/master/drivers/hid/hid-playstation.c>
- Linux HID IDs (Sony PID):
  <https://github.com/torvalds/linux/blob/master/drivers/hid/hid-ids.h>
- SDL PS4 driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_ps4.c>
- SDL PS5 driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_ps5.c>
- SDL 8BitDo driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_8bitdo.c>
- SDL GameSir driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_gamesir.c>
- SDL Flydigi driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_flydigi.c>
- SDL USB IDs:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/usb_ids.h>
- openflydigi (V2 protocol, CC0):
  <https://github.com/mkaliaha/openflydigi>
- flydigictl (V1/V2, GPL-3):
  <https://github.com/pipe01/flydigictl>
- flydigi-apex4-linux (Apex 4 protocol, MIT):
  <https://github.com/Jackwmtr/flydigi-apex4-linux>
- Nintendo Switch Reverse Engineering:
  <https://github.com/dekuNukem/Nintendo_Switch_Reverse_Engineering>
- 8BitDo support:
  <https://support.8bitdo.com/>
- GameSir:
  <https://www.gamesir.hk/>
