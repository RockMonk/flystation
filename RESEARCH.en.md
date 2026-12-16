> English translation of [RESEARCH.md](./RESEARCH.md).

# Research: a Flydigi Space Station alternative for Linux (Vader 4 Pro)

Date: 2026-12-01. Project goal: a native Linux application in Rust replacing
Flydigi Space Station (device configuration) and reWASD (mapping/macros/gyroscope),
with the primary target platform **CachyOS (Arch)** and the **Flydigi Vader 4 Pro** gamepad.

> Legend: ✅ — verified against sources/documentation; ⚠️ — requires hardware verification
> (we have the gamepad; this is part of Phase 0 of the plan).

---

## 1. Hardware: Flydigi Vader 4 Pro

- Hall-effect sticks (adjustable tension — mechanical, not software), Hall-effect
  triggers, mechanical ABXY, 4 rear buttons **M1–M4**, extra buttons **C/Z**,
  6-axis IMU (gyroscope + accelerometer), 2 rumble motors + **trigger rumble**,
  RGB lighting, polling rate up to 1000 Hz (2.4G dongle / wired).
- Connection modes: XInput, DInput, Switch, Android, Bluetooth. Switching —
  via button combinations (see the manual; confirm on hardware ⚠️).
- MCU: WCH CH57x (Vader 3 Pro — CH571, Apex 4 — CH573). ✅ (flydigictl, PROTOCOL.md)

### USB identifiers and modes

| Mode | VID:PID | What Linux sees | Source |
|---|---|---|---|
| XInput (dongle/wired) | `045e:028e` | Xbox 360 pad, `xpad` driver; **extra buttons and gyro not visible** | ✅ flydigictl, Arch BBS |
| DInput / 2.4G dongle | `04b4:2412` (Cypress) | 4 HID interfaces; iface 2 — vendor protocol (everything) | ✅ SDL, PROTOCOL.md |
| DInput wired | `04b4:2412` | same, but the vendor stream is ~500 Hz instead of 1000 | ✅ PROTOCOL.md (Apex 4) |
| The `37d7:3001` variant | `37d7:3001` | iface 0, the same V1 report `0x04` | ⚠️ padctl TOML; this PID is absent from SDL — find out what mode/firmware this is |
| Bluetooth | `0005:04b4:2412` | one HID device, **no vendor collections** → gyro/rumble unavailable; sticks are signed (−128..127); transmission only on input change | ✅ PROTOCOL.md (Apex 4); verify for V4P ⚠️ |

SDL constants (`src/joystick/usb_ids.h`): ✅
```c
USB_VENDOR_FLYDIGI_V1 = 0x04b4   // old generation (Vader 2/3/4, Apex 2/3/4, Direwolf)
USB_VENDOR_FLYDIGI_V2 = 0x37d7   // new generation (Apex 5/6, Vader 5)
USB_PRODUCT_FLYDIGI_V1_GAMEPAD = 0x2412
USB_PRODUCT_FLYDIGI_V2_APEX  = 0x2501  // Apex 5
USB_PRODUCT_FLYDIGI_V2_APEX6 = 0x2502
USB_PRODUCT_FLYDIGI_V2_VADER = 0x2401  // Vader 5 Pro
USB_USAGEPAGE_VENDOR_FLYDIGI = 0xFFA0
```

### HID interfaces in DInput (`04b4:2412`) ✅ (PROTOCOL.md, measurements on Apex 4)

| Iface | Purpose | Contents |
|---|---|---|
| 0 | Gamepad | 9-byte report at 500 Hz: 8-bit sticks (X/Y/Z/Rz), 4-bit hat, 19 buttons, Brake/Accelerator (analog triggers) |
| 1 | Mouse | silent until the proprietary gyro-mouse mode is enabled |
| 2 | **Vendor, usage page `0xFFA0`** | 32-byte report `0x04`, 1000 Hz (dongle) / 500 Hz (wired) — **IMU and command channel are here** |
| 3 | Vendor, usage page `0xFFEE` | report `0x05`, 63 bytes; not investigated (OTA?) |

Look for iface 2 by the descriptor prefix `06 a0 ff`, not by VID/PID (all interfaces
share the same IDs; a command written to the wrong interface is silently ignored).

### Current state of Linux support (December 2026)

- **SDL**: the `SDL_hidapi_flydigi.c` driver supports the Vader 4 Pro (PR #12874, May 2025):
  all buttons incl. M1–M4/C/Z, gyro, accel, rumble (including trigger rumble). ✅
- **Steam**: bundles its own SDL — support lags behind; issue
  ValveSoftware/steam-for-linux#12103: the V4P in DInput is not detected, C/Z are not visible.
  Workaround — an SDL patch + `bwrap` (the vader5-pro-linux-fix project, for V5P). ✅
- **Kernel**: `hid-flydigi` — patches by Denis Benato (v4/v5, September 2026), **Vader 5
  Pro only**, not in mainline. The conflict with `xpad` is resolved via an ignore table in xpad. Steam in
  HID mode loses gyro/extra buttons. ✅ (LWN)
- **Arch/CachyOS**: typical problems — wireless DInput "visible but no input comes through",
  XInput not recognized; `xpad` occupies the interface (`LIBUSB_ERROR_BUSY`).
  An unresolved thread on bbs.archlinux.org (including a CachyOS user, Oct 2025). ✅
- Conclusion: **no existing solution provides full Space Station + reWASD functionality for the V4P on
  Linux** — our niche is confirmed.

---

## 2. The V1 protocol ("old dialect") — Vader 4 Pro

Two generations of the Flydigi protocol: `IsOldProtocol() = VendorId != 0x37D7` (their SDK).
The V4P is V1. Framing is shared across Apex 3/4, Vader 3/4, Direwolf 3/4; **sensor scales
are model-specific** and must be measured. ✅

### Input report `0x04`, 32 bytes (iface 2)

SDL filters on: `data[0] == 0x04 && data[1] == 0xFE`. ✅

| Bytes | Field | Note |
|---|---|---|
| 0 | report id `0x04` | |
| 1 | marker `0xFE` | in command responses this is NOT `0xFE` |
| 7 | extra buttons | SDL: bit0=**C**, bit1=**Z**, bit2=M1, bit3=M2, bit4=M3, bit5=M4 ⚠️ (see the discrepancy below) |
| 8 | bit3=**Home/Guide**; bit0='+' (toggles gyro-mouse, SDL does not pass it through); bit4='−' (Vader 2 only) | |
| 9 | bits0–3 = hat (1=Up, 2=Right, 4=Down, 8=Left); bit4=A, bit5=B, bit6=Back/Select, bit7=Y | ✅ SDL |
| 10 | bit0=X, bit1=Start, bit2=LB, bit3=RB, bit4=LT(digital), bit5=RT(digital), bit6=LS, bit7=RS | ✅ SDL |
| 11:12 | accel X, i16 LE | SDL: `values[0] = -raw` |
| 13:14 | accel Y, i16 LE | SDL: `values[2] = raw` |
| 15:16 | accel Z, i16 LE | SDL: `values[1] = raw`; **byte 15 = command echo in responses** |
| 17 | Left stick X, u8, center `0x7f` | |
| 18 | gyro **yaw low** | "split" int16: low=18, high=20 |
| 19 | Left stick Y, u8 | |
| 20 | gyro **yaw high** | |
| 21 | Right stick X, u8 | |
| 22 | Right stick Y, u8 | |
| 23 | LT analog, 0..255 | |
| 24 | RT analog, 0..255 | |
| 26:27 | gyro **pitch**, i16 LE | |
| 29:30 | gyro **roll**, i16 LE | |

**⚠️ Button map discrepancy.** SDL (tested, accepted upstream): byte 7 —
C/Z = bits 0/1, M1..M4 = bits 2..5; byte 9 — A/B/Back/Y = bits 4..7; byte 10 —
X/Start/LB/RB/LT/RT/LS/RS = bits 0..7.
padctl TOML: byte 7 — M3/M4/M1/M2 = bits 0..3 (does not map C/Z at all); byte 9 —
Y/B/A = bits 0/2/3, Select = 8.1; byte 10 — RS/LS/RT/LT/RB/LB/Start/X = bits 0..7.
The maps are incompatible; SDL agrees with the Apex 4 measurements (mask `0x3C` for M1–M4).
**✅ Resolved on hardware (2026-12-01): the SDL map is correct for the Vader 4 Pro (DInput,
04b4:2412) — all 19 buttons + hat confirmed by an interactive test; the padctl map
is wrong for this unit. See `docs/PROTOCOL-V4P.md` and `v1::parse_buttons`.**

### Sensor scales (need measurement for V4P ⚠️)

SDL for the Vader 4 Pro (and Vader 3 Pro): ✅ code, but accuracy is questionable
- gyro: `raw * DEG2RAD(72000) / INT16_MAX` (pitch, yaw; sign −), roll: `DEG2RAD(1200)` (−)
  → ≈2.2 °/s per LSB for pitch/yaw and 0.037 for roll.
- accel: `raw * g/256` (i.e. 256 LSB/g).

For comparison, Apex 4 measurements (flydigi-apex4-linux): pitch 0.377 °/s/LSB,
yaw 0.400, roll 0.114; accel ~800 LSB/g (different per axis!). SDL for the Apex 4 gives
0.389/0.389/0.107 — close to the measurements. The SDL values for the V4P (72000/1200, 256 LSB/g)
differ from the Apex 4 orders of magnitude and from PROTOCOL.md's claim "Vader 3 Pro = 4096/g".
**Conclusion: measure the V4P scales ourselves** (methodology: ellipsoid fitting of accel against
gravity + anchoring gyro with rotations to known angles; tools are available in
flydigi-apex4-linux `tools/`). Axis signs — empirically (SDL inverts pitch/yaw/roll).

### Rates and stream behavior ✅

- Dongle: IMU 1000 Hz; wired: ~500 Hz (SDL + PROTOCOL.md).
- **The IMU streams unconditionally**, no enable command is needed (the old belief
  from SDL issue #10161 was disproven). A case of "the stream froze for minutes" was observed — the driver
  must be able to reinitialize.
- After connection, the pad responds to commands BEFORE the stream starts — allow a few seconds.
- Bluetooth: no vendor interface → gyro/rumble unavailable; transmission only on
  input change; `HIDIOCGINPUT` returns zeros (~315 ms). Verify for the V4P ⚠️.

### Command channel (V1) ✅

Write: 12 bytes `[0x05, cmd, args...]` to **iface 2** (vendor).
Response: NOT a separate report — it arrives in the same `0x04` stream, recognized by the **command echo in byte 15**
(and `data[1] != 0xFE`).

| Command | Purpose | Format |
|---|---|---|
| `0xEC` (236) | device info | request `[05 EC 00×10]`; response below |
| `0x0F` (15) | rumble | `[05 0F left right lt rt]` (0..255; SDL sends 6 bytes, incl. trigger motors) |
| `0x11` (17) | dongle version | response: `p[0]=4, p[1]=17`, 2 version bytes |
| `0xEB` (235), `0xEA` (234), `0xE7` (231), `0xE5` (229), `0x33` (51) | config blob transfer (reading/writing profiles and LED) | exact roles — in the flydigictl sources `pkg/flydigi/protocol/dinput/` ⚠️ |

The `0xEC` response (measured on Apex 4; cross-check for V4P ⚠️):

| Byte | Field |
|---|---|
| 3 | DeviceType: **85, 91, 105 = Vader 4 Pro** (84=Apex 4, 80/81=Vader 3 Pro, 130=Vader 5 Pro…) |
| 5–8 | MAC (serial number) |
| 9–10 | firmware version (LE) |
| 11 | battery: **level 0..5**, 6 = charging (NOT percent! multiply by 20) |
| 12 | CPU (2 = wch ch573) |
| 13 | connection: 0 = dongle, 1 = wired |
| 14 | motion sensor type |

### What can be configured on the device (Space Station surface)

From `flydigictl/pkg/flydigi/config/beans.go` (Vader 3 Pro, same dialect; cross-check for V4P ⚠️): ✅

- **KeyMapping** — button remapping: GamePad / Keyboard / Mouse / Burst (turbo) / Virtual /
  Macro / KeyboardBurst / MouseBurst; Turbo, TurboType, Priority; Front/Side/Ext/Fn/Virtual positions;
  menu functions (volume, brightness, play/pause, Xbox Game Bar…).
- **JoyMapping** — per-stick **Curve** (Point0_X/Y, Point1_X/Y, End, Zero≈deadzone, Type).
- **TriggerMapping** — Curve, **AutoTrigger** (modes, MixedBorder/Params), **TriggerMotor**
  (LineGear/MicrGear: Min/Max/Filter/Vibrlimit/Scale/TimeLimit) — an analog of adaptive triggers.
- **MotionMapping** — on-device gyro mapping: Mode, Sensity/X/Y, DeadZero/Zero,
  activation button (OpenKey), SimType.
- **Macro** — step lists (Btn, State, TriggerTime / Duration, Interval, UpDuration),
  TriggerType, name, TotalTime.
- **LED** — modes: Off / Streamlined / Breathing / Gradient / Feedback / Steady;
  brightness 0–100, speed 0–100, RGB groups (16 groups × 10 units).
- **Motor** — MainSwitch, Left/Right: Type, Min, Max, Scale.
- Read/write: `CommandReadConfig(ConfigID)`, `CommandSendConfig(Data, ConfigID)`,
  a separate LED config. Profiles — multiple slots (ConfigID).

### The V2 protocol (new generation — for the future) ✅

Apex 5/6, Vader 5 Pro: framing `5A A5`, command report id `0x03`, input `0xEF`;
commands: `0x01` info, `0x07` check architecture, `0x10` get status, `0x11` set status,
`0x12` haptic, `0x1C` **acquire controller** (with an app tag, e.g. "SDL"; heartbeat
30 s; without acquire, input may not flow). Space Station has an "Allow third-party
apps to take over mappings" setting. Vader 5 uses **unnumbered reports** (no report id,
all offsets shifted by 1). Not needed for the V4P, but the architecture should be built extensible.

---

## 3. Existing projects (what we take)

| Project | Language / license | V4P support | What's useful |
|---|---|---|---|
| **SDL `SDL_hidapi_flydigi.c`** (libsdl-org/SDL) | C / zlib | ✅ full (buttons, gyro, rumble) | Reference V1/V2 parser, constants, scales, init sequence |
| **BANANASJIM/padctl** | Zig / LGPL-2.1 | ✅ TOML configs `vader4-pro.toml` (37d7:3001) and `vader4-pro-04b4-2412.toml` (DInput/2.4G) | Declarative TOML device descriptions; uinput/UHID output; layers, gyro-mouse, macros, FF passthrough, hotplug, exclusive grab, hot-reload. Architectural reference #1. ⚠️ button map diverges from SDL |
| **pipe01/flydigictl** | Go / GPL-3 | ❌ (Vader 3 Pro; "probably works" for V3/V2/Direwolf2) | Device configuration (profiles, LED, curves, macros) via config blobs; DBus daemon + CLI; libusb; requires DInput/XInput and unloading xpad |
| **Jackwmtr/flydigi-apex4-linux** | Python / MIT | ❌ (Apex 4; framing shared with V4P) | **docs/PROTOCOL.md — the best "old dialect" measurements**; DualSense emulation via uhid; sensor calibration methodology (`tools/`); SDL-ignore via environment.d; udev nuances (rules < 73) |
| **mkaliaha/openflydigi** | Python / MIT (backend) + GPL (GUI) | ❌ (Apex 5/6, Vader 5 exp.) | PROTOCOL.md (CC0), 840-byte profiles, macros, LED, haptics, DualSense relay (uhid + USB/IP), **write safety model** (read-back, rollback, chunked writes, confirmation gates), Qt/Kirigami GUI |
| **AhmedAmrNabil/DS4Windows-Vader4Pro** | C# / GPL-3 | ✅ (Windows) | Detects all buttons incl. M1–M4, C, Z (per release notes); reference for the Windows approach (ViGEm) |
| **DuncanTPerkins/vader5-pro-linux-fix** | shell/C / MIT | ❌ (V5P) | SDL patch for Steam via bwrap; udev rule unbinding xpad from iface 0; description of numbered vs unnumbered reports |
| **hid-flydigi** (kernel patches, Denis Benato) | C / GPL-2 | ❌ (V5P only, not in mainline) | Kernel approach; xpad conflict; the Steam HID-vs-evdev problem |
| TJLawInOrbit/tux-invader | ? | ❌ (V5P) | gyro aiming, LED, per-game profiles on Linux |
| FilipVajgand/openvader | Swift? / MIT | ❌ (V5P, macOS) | full V5P configurator — UX reference |
| AltMugen/Vader5-Control | Python | ❌ (V5P) | configurator + SDL patches |
| RafaelDiasCampos/ApexSenseBridge-Linux | ? | ❌ (Apex 4/5/6) | bridge to DualSense |
| **input-remapper** (sezanzeb) | Python / GPL-3 | universal | evdev→uinput remapping, GUI; architectural reference |
| **AntiMicroX** | C++ / GPL-3 | universal | gamepad→kbd/mouse, profiles, tray |
| **MoltenGamepad** | C++ / GPL-2 | universal | uinput joysticks, layers |
| **SC Controller** | Python / GPL-2 | Steam Controller | gyro mapping, radial menu — UX reference |
| **games-on-whales/inputtino** | C++ + **Rust bindings** (crates.io) | virtual devices | Xbox/PS5/Switch pad emulation with gyro via uinput+uhid; used in Wolf |
| **flukejones/uhid-virt** | Rust / MIT? | virtual HID | UHID wrapper in Rust |
| **usehid** | Rust | virtual HID | cross-platform virtual HID (mouse/kbd/gamepad) |

Key takeaway: **the V4P protocol has already been reverse-engineered by the community** (SDL + padctl + PROTOCOL.md) —
we do not need to start RE from scratch. What is needed: hardware verification, IMU scale measurement,
and a full mapping engine + configurator, which nobody has as a combined package.

Popular third-party pads (Sony DS4/DualSense, 8BitDo, GameSir, other Flydigi)
are covered separately: **`docs/DEVICE_SUPPORT_RESEARCH.md`** — which protocols are open,
what the Linux kernel already exposes via `hid-playstation`/evdev, VID/PID, the amount of work, and
what can realistically be verified without a physical device.

---

## 4. reWASD — the functionality benchmark (v9.5)

Compiled from rewasd.com, help.rewasd.com, and overview pages:

**Remapping**
- Gamepad → keyboard/mouse and back (kbd/mouse → virtual gamepad).
- Button swap / mute; gamepad buttons inside combos.
- "Apply to Physical Controller" — output directly to the physical device.
- Grouping up to 4 devices into one; Device Performance (speeding up cycling macros).
- Battery in the tray.

**Activators (press types)** ✅ (release 3.1.0 + help)
- Single press, Double press, Triple press, **Long press**, Start press, Release press.
- **Toggle** (a tap turns emulation on/off), **Turbo / Rapid Fire** (repeat while held).
- Configurable press time (Press Time) for long/double/triple, shortcuts, slots.

**Layers and shortcuts**
- **Shift mode**: up to 10 additional layouts (3 in Basic).
- Shortcuts: mapping to 2–4-button combinations.
- **4 slots** of configs simultaneously, switching via hotkey (2–3 buttons).

**Combos / macros**
- Sequences of keys/buttons/mouse with **pauses, rumble, breaks**.

**Analog controls**
- **Stick/trigger zones**: up to 3 mappings per zone (e.g. light/heavy deflection).
- **Response curves** and **deadzones** for sticks/triggers.
- Mouse → virtual stick.
- Analog Key Control (analog keyboards): actuation points, Rapid Trigger.

**Gyroscope**
- Gyro → mouse / stick (aiming).
- **Virtual gyroscope**: emulating gyro with sticks/triggers/buttons (yaw/roll/pitch).

**Virtual controllers**
- Xbox 360, Xbox One, DS4, DS3, Nintendo Switch Pro.

**Overlays and misc**
- **Radial Menu** (in-game command wheel), **Custom Crosshair** (crosshair overlay).
- **Apps autodetect** — automatic config application per-game/per-app.
- Community configs (a library of ready-made profiles).
- Set the Vibration (rumble configuration/test), rumble in combos.
- Send Input (external scripts send events through the mapping), Mobile Controller (phone as a pad).

**What is NOT in our MVP** (but accounted for in the architecture): grouping 4 devices,
mobile app, console bridging, analog keyboards, ESP32 adapters.

---

## 5. The Rust ecosystem for the project

### Working with devices (cross-platform)
- **hidapi-rs** — ✅ the PRIMARY choice for HID: works on Linux/macOS/**Windows**
  (the same path SDL takes). Report read/write, enumeration — a single API on all OSes.
  Alternative: **nusb** (pure-Rust USB, also cross-platform) — if low-level
  control is needed; **hidreport** — a HID descriptor parser.
- **evdev** (v0.13) — ⚠️ Linux only: enumeration, grab, event reading, **uinput
  `VirtualDevice`** (absolute axes, buttons, FF). Hidden behind the platform abstraction (PAL).
- **uhid-virt** (flukejones) — ⚠️ Linux only: UHID devices that kernel drivers
  pick up (hid-playstation for DS4/DS5, hid-nintendo for Switch Pro).
- **inputtino** (Rust bindings to C++) — ready-made virtual Xbox/PS5/Switch
  pad profiles with gyro; mostly Linux-oriented — we will evaluate it during implementation.
- **vigem-client** (Rust bindings to ViGEmClient) — ✅ **Windows**: virtual
  Xbox 360/Xbox One/DS4 via the **ViGEmBus** driver (nefarius). The analog of uinput/uhid.
- **HidHide** (nefarius, Windows) — hiding the physical device from games/Steam;
  the analog of Linux exclusive grab + SDL ignore-hints.
- **windows** crate — SendInput (virtual keyboard/mouse), GetForegroundWindow
  (per-app profiles), WM_DEVICECHANGE (hotplug) on Windows.
- **udev** / libudev-sys — ⚠️ Linux only: hotplug monitoring.

### Platform abstraction (PAL) — groundwork for Windows
The core (protocol, mapping engine, profiles) has **no OS dependencies**. Everything OS-specific
sits behind traits in the `platform` crate, with implementations selected via `cfg(target_os)`:

| Capability | Linux | Windows |
|---|---|---|
| HID read/write | hidapi (hidraw) | hidapi (WinUSB/HID) — **the same code** |
| Virtual gamepad | uinput (evdev) / uhid (DS4/Switch) | ViGEmBus (vigem-client) |
| Virtual kbd/mouse | uinput | SendInput (windows crate) |
| Hiding the physical device | exclusive grab + SDL ignore-hints | HidHide |
| Hotplug | udev monitor | WM_DEVICECHANGE / RegisterDeviceNotification |
| IPC UI↔daemon | Unix socket | Named pipe |
| Active application | /proc + Wayland portals | GetForegroundWindow + process name |
| Autostart | systemd user service | Windows service / Run key / Task Scheduler |
| Overlays (radial menu) | layer-shell / X11 | layered window (WS_EX_LAYERED) |
| Config paths | XDG (dirs crate) | %APPDATA% (dirs crate) |

- **interprocess** crate — ✅ cross-platform local IPC: Unix domain sockets
  (Linux) + named pipes (Windows) under one API. Recommendation: JSON-RPC on top of it.
- **dirs** crate — cross-platform config/log/state paths.
- **tokio** — cross-platform async (or epoll/IOCP for the 1000 Hz hot path).

### Daemon, profiles, logging
- Profiles: **serde + toml** (human-readable, like padctl) with a JSON schema; import/export.
- Logging: **tracing** + **tracing-subscriber** (per-module/target EnvFilter,
  spans) + **tracing-appender** (file rotation). stderr + file, optionally JSON.
  The `trace` level — report hex dumps (feature-gated, off by default for
  hot-path performance). Latency metrics — separate spans/events.
- Linux: udev rules for hidraw/uinput (uaccess; **rule number < 73**, otherwise
  TAG+="uaccess" will not work — a lesson from PROTOCOL.md); systemd user service.
- Windows: ViGEmBus/HidHide installation, service/autostart — a separate phase of the port.

### UI frameworks (the choice is the user's; the architecture allows deferring it)

| Framework | Maturity (late 2026) | Approach | License | Pros for us | Cons |
|---|---|---|---|---|---|
| **egui / eframe** | 0.x, very popular | immediate mode, own renderer | MIT/Apache-2 | fastest to build; ideal for live visualization of sticks/gyro/buttons; pure Rust; small binary | not a "native" look; API churn |
| **iced** | 0.x (experimental per README) | Elm (model-update-view), own renderer | MIT | clean type-safe architecture; used in COSMIC (System76) | Elm learning curve; no live-preview |
| **Slint** | **stable 1.x** | declarative `.slint` DSL, own renderer | GPLv3 / royalty-free / commercial | polished product UI; live-preview; stable | yet another mini-language; licensing (GPL fits our project) |
| **Tauri 2** | **stable** | web frontend in the system webview + Rust core | MIT/Apache-2 | any web technologies (React/Svelte), rich graphics; stability | webview dependency (webkit2gtk), heavier; UI in JS/TS |
| **Dioxus** | 0.x | React-like rsx!, webview (GPU rendering exp.) | MIT/Apache-2 | familiar to React developers; all Rust | pre-1.0; webview |
| **GPUI** (Zed) | pre-1.0, frequent breaking changes | GPU rendering, builder API | Apache-2? | highest performance | little documentation; risky |
| Floem / Makepad / Xilem / Vizia | young | various | MIT/Apache | interesting | immature for a product |
| GTK4-rs | mature | native GNOME widgets | LGPL | native look, maturity | more boilerplate; not KDE-style |
| cxx-qt | mature Qt | Qt/QML + Rust | LGPL/commercial | native KDE look | complex build |

**✅ User's choice (2026-12-01): iced.** Cross-platform (Linux/Windows/macOS,
wgpu rendering) — fits the requirement of a future Windows port. The Elm architecture
(Model–Message–Update–View) maps naturally onto daemon+IPC: `Message` = IPC events,
`Subscription` = the device state stream, the `canvas` widget = pad visualization and
the curve editor. Tray — via the `tray-icon` crate. Risk: iced 0.x, the API changes between
minors — we pin the version in the workspace and update deliberately.

### Testing (tools)
- **cargo test** — unit tests: parser on fixtures, engine on a virtual clock
  (`Clock` trait), curves/zones.
- **proptest** — property tests of analog transformations (curve monotonicity,
  deadzone boundaries, normalization roundtrip).
- **Integration**: mock `DeviceIo` → engine → virtual device loopback
  (Linux: read the created uinput/uhid via evdev; Windows: ViGEm test sink).
- **Hardware checklists** — performed with a real V4P (see PLAN.md).
- **CI**: GitHub Actions, **ubuntu-latest + windows-latest** matrix from day one —
  cross-platform compatibility is checked continuously, not at the end.

---

## 6. Risks and open questions

1. **⚠️ SDL vs padctl button map discrepancy** — resolve with a hardware test (Phase 0).
2. **⚠️ V4P gyro/accel scales** — measure them (apex4-linux `tools/` methodology);
   the SDL values are questionable.
3. **⚠️ `37d7:3001`** — what mode is this (new dongle firmware? a separate endpoint?) —
   check lsusb in all modes.
4. **⚠️ V4P Bluetooth** — confirm the absence of the vendor interface; if so —
   honestly limit functionality in BT mode (like apex4-linux).
5. **xpad conflict**: in XInput mode xpad occupies the device; either DInput mode
   or udev unbinding is needed (like vader5-pro-linux-fix). Do not unload xpad globally (it would break
   other pads) — unbind the specific interface.
6. **Double input**: SDL/Steam already read the V4P themselves — the daemon must hide the physical
   device (exclusive hidraw grab + `SDL_GAMECONTROLLER_IGNORE_DEVICES` /
   `SDL_JOYSTICK_HIDAPI_FLYDIGI=0` via environment.d, like apex4-linux).
7. **Writing configs to the device** (commands 235/234/231/229/51): the exact format —
   from flydigictl `dinput/`; risk of corrupting settings → only after read-back,
   backups and confirmation gates (the openflydigi safety model).
8. **Anti-cheat**: remappers (including reWASD) get banned in some online games —
   document it, do not promise a bypass.
9. **Wayland**: overlays (radial menu, crosshair) — via layer-shell (gtk-layer-shell
   or wlr-layer-shell); per-app auto-profiles — detecting the active window is harder
   (DBus portals / compositor-specific; fallback — by processes).
10. **Latency**: 1000 Hz input; an allocation-free hot path, epoll; goal < 1 ms
    of added delay; measure via evdev timestamps.
11. **Firmware dependence**: behavior may change with fw (SDL checks
    minimum versions for V2) — store the version in the device profile, log it.

---

## 7. Local system (verified 2026-12-01)

- OS: CachyOS (Arch-based), Rust **1.98.1** / cargo 1.98.1 installed.
- The gamepad was **not connected** at the time of the check (no Flydigi in lsusb) — Phase 0 starts
  with connecting it and capturing dumps in all modes.
- There are hidraw devices (from other peripherals), Bluetooth 5.4 (Realtek).
- Project working directory: `/home/monkz/Загрузки/Flydigi Linux (Vader 4 Pro)/`.

---

## 8. Sources

- https://github.com/libsdl-org/SDL — `src/joystick/hidapi/SDL_hidapi_flydigi.c`, `src/joystick/usb_ids.h`
- https://discourse.libsdl.org/t/sdl-add-flydigi-vader-4-pro-hidapi-support-12874/59822
- https://github.com/BANANASJIM/padctl — `devices/flydigi/vader4-pro*.toml`, docs
- https://github.com/pipe01/flydigictl — `pkg/flydigi/{protocol,config}`
- https://github.com/Jackwmtr/flydigi-apex4-linux — `docs/PROTOCOL.md`
- https://github.com/mkaliaha/openflydigi — PROTOCOL.md, docs/
- https://github.com/AhmedAmrNabil/DS4Windows-Vader4Pro
- https://github.com/DuncanTPerkins/vader5-pro-linux-fix
- https://lwn.net/Articles/1093902/ — hid-flydigi v4
- https://patchew.org/linux/20260915171425.11058-1-denis.benato@linux.dev/ — hid-flydigi v5
- https://github.com/ValveSoftware/steam-for-linux/issues/12103
- https://bbs.archlinux.org/viewtopic.php?id=304819
- https://www.rewasd.com/advanced-controller-mapping
- https://www.rewasd.com/releases/release-3.1.0 — activators
- https://help.rewasd.com/basic-functions/activators.html
- https://help.rewasd.com/installation-notes/basic-and-advanced-features.html
- https://jikefan.com/en/app/rewasd/9.5
- https://github.com/games-on-whales/inputtino ; https://crates.io/crates/inputtino
- https://github.com/flukejones/uhid-virt ; https://crates.io/crates/uhid-virt
- https://docs.rs/evdev ; https://crates.io/crates/usehid
- https://www.ruststudio.org/rust-gui-frameworks
- https://github.com/iced-rs/iced — UI framework (chosen)
- https://github.com/nefarius/ViGEmBus ; https://github.com/nefarius/HidHide — Windows virtual pad / device hiding
- https://crates.io/crates/vigem-client ; https://crates.io/crates/interprocess ; https://crates.io/crates/dirs ; https://crates.io/crates/tracing-appender
- https://github.com/TJLawInOrbit/tux-invader ; https://github.com/FilipVajgand/openvader ; https://github.com/AltMugen/Vader5-Control ; https://github.com/RafaelDiasCampos/ApexSenseBridge-Linux
