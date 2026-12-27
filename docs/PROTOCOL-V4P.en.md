> English translation of [PROTOCOL-V4P.md](./PROTOCOL-V4P.md).

# Flydigi Vader 4 Pro protocol — hardware verification (Phase 0)

Living document. ✅ — verified on a real device; ⚠️ — hypothesis/awaiting verification.
Device: Flydigi VADER4, mode **DInput**, connection — 2.4G dongle.
Date of first verification: 2026-12-01.

## 1. Identification ✅

`lsusb`: `04b4:2412 Cypress Semiconductor Corp. Flydigi VADER4`
(the `37d7:3001` variant from padctl **does not occur** on this unit — classic DInput).

4 HID interfaces (hidraw at the time of capture):

| Iface | hidraw | Usage page | Purpose |
|---|---|---|---|
| 0 | hidraw2 | 0x01 (Gamepad) | 9-byte gamepad report |
| 1 | hidraw5 | 0x01 (Mouse) | gyro-mouse (silent without the proprietary mode) |
| 2 | **hidraw6** | **0xFFA0** | **protocol: input 0x04 (32B), output 0x05 — IMU + commands** |
| 3 | hidraw7 | 0xFFEE | 63-byte vendor (not investigated) |

> hidraw numbers change on reconnection — select the interface by usage page `0xFFA0`
> (or interface_number == 2), not by a fixed path.

## 2. HID descriptors ✅

### iface 2 (vendor 0xFFA0) — the protocol one
```
06 a0 ff 09 01 a1 01 09 03 85 04 15 80 25 7f 35
00 45 ff 75 08 95 1f 81 02 09 05 85 05 15 80 25
7f 35 00 45 ff 75 08 95 1f 91 02 c0
```
- Usage Page `0xFFA0`; Input: report id **4**, 31 bytes (→ 32 with the id); Output: report id **5**, 31 bytes.

### iface 0 (gamepad)
```
05 01 09 05 a1 01 75 08 95 04 15 00 26 ff 00 35
00 46 ff 00 09 30 09 31 09 32 09 35 81 02 75 04
95 01 25 07 46 3b 01 65 14 09 39 81 42 65 00 25
01 45 01 05 0c 09 69 75 01 95 01 81 02 05 09 09
14 09 13 09 12 09 11 09 10 09 0f 09 0e 09 0c 09
0b 09 0a 09 09 09 08 09 07 09 06 09 05 09 04 09
03 09 02 09 01 75 01 95 13 81 02 05 02 15 00 26
ff 00 09 c5 09 c4 95 02 75 08 81 02 c0
```
4×8-bit axes (X/Y/Z/Rz), 4-bit hat (null), 1 consumer bit, 19 buttons, Brake/Accelerator (2×8-bit).

### iface 1 (mouse), iface 3 (0xFFEE)
See the dump in the session history; mouse — report id 2, 5 buttons, X/Y 12-bit rel, wheel.
0xFFEE — report id 5, 63 bytes, input/output/feature.

## 3. Live stream ✅

- Reports: `id=0x04`, marker `data[1]=0xFE`, length **32 bytes**.
- The stream runs **without any enable commands** (IMU unconditional), at a high rate (dongle ~1000 Hz).
- Reading via hidapi `open_path` + `read_timeout` works without a grab (doesn't interfere with Steam).

Idle sample (`tests/fixtures/vader4pro_idle.txt`):
```
04 fe 66 00 00 00 00 00 00 00 00 07 00 13 00 fe 00 7f 00 7f 00 7f 7f 00 00 00 00 00 00 f5 ff 00
```

## 4. Input report map (✅ buttons confirmed on hardware 2026-12-01)

| Bytes | Field | Idle | Status |
|---|---|---|---|
| 0 | report id | 04 | ✅ |
| 1 | marker | fe | ✅ |
| 7 | C/Z/M1–M4 | 00 | ✅ bits confirmed |
| 8 | Home/'+'/'−' | 00 | ✅ Home=0x08 ('+' not tested) |
| 9 | hat (bits0–3) + A/B/Back/X (bits4–7) | 00 | ✅ confirmed, X cross-checked with SDL |
| 10 | Y/Start/LB/RB/LT/RT/LS/RS | 00 | ✅ confirmed, Y cross-checked with SDL |
| 11:12 | accel X | 0x0007 | ✅ axis |
| 13:14 | accel Y | 0x0013 | ✅ axis |
| 15:16 | accel Z | 0x00fe≈254 | ✅ ~1g at g/256 |
| 17 | LX | 7f | ✅ center |
| 18 | gyro yaw lo | 00 | ✅ |
| 19 | LY | 7f | ✅ |
| 20 | gyro yaw hi | 00 | ✅ |
| 21 | RX | 7f | ✅ |
| 22 | RY | 7f | ✅ |
| 23 | LT | 00 | ✅ |
| 24 | RT | 00 | ✅ |
| 26:27 | gyro pitch | 0000 | ✅ |
| 29:30 | gyro roll | fff5 (noise) | ✅ |

**Button bits — ✅ confirmed by an interactive test (one press at a time, 2026-12-01):**
- byte 7: bit0=C, bit1=Z, bit2=M1, bit3=M2, bit4=M3, bit5=M4
- byte 8: bit3=Home, bit0='+' (gyro-mouse toggle, not tested)
- byte 9: hat=bits0–3 (1=Up,2=Right,4=Down,8=Left); bit4=A, bit5=B, bit6=Back, bit7=X
- byte 10: bit0=Y, bit1=Start, bit2=LB, bit3=RB, bit4=LT, bit5=RT, bit6=LS, bit7=RS

> Correction 2026-12-03: in the first version the X/Y labels were swapped.
> Cross-check with `SDL_hidapi_flydigi.c`: byte 9 `0x80` is `SDL_GAMEPAD_BUTTON_WEST`
> (physical X), byte 10 `0x01` is `SDL_GAMEPAD_BUTTON_NORTH` (physical Y).
> A live UI test ("I press X — Y lights up") confirmed this.

> ✅ The discrepancy with padctl is **resolved**: the SDL map is correct for this unit
> (Vader 4 Pro, DInput, 04b4:2412). The padctl map probably refers to a different
> variant/firmware (`37d7:3001`) or is simply wrong. Implementation: `v1::parse_buttons`
> + the `buttons_confirmed_map` test (values captured from the real device).
> Button-press log: `crates/flydigi-proto/tests/fixtures/vader4pro_buttons.txt`.

## 5. Sensor scales — ✅ confirmed on hardware

Measurement: integrating the raw values over time during rotations through a known angle
(CLI `gyro --angle N`), 2026-12-01. The axes were separated with clean movements:

| Motion | Main field | Integral | Scale | Full-scale | SDL |
|---|---|---|---|---|---|
| yaw 360° (horizontal) | yaw (18+20) | 165.6 LSB·s | 2.17 °/s/LSB | ~71231 | 72000 ✅ |
| pitch 90° (tilt forward) | pitch (26:27) | 44.0 LSB·s | 2.04 °/s/LSB | ~66963 | 72000 ✅ |
| roll 90° (tilt sideways) | roll (29:30) | 2577 LSB·s | 0.0349 °/s/LSB | ~1144 | 1200 ✅ |

The 1–7% deviations come from the error of manual angles (a full 360° turn is more accurate than tilts).
**We accept SDL's factory values:**
- **gyro pitch/yaw: 72000°/s full-scale** (`72000/32768 ≈ 2.197 °/s/LSB`);
- **gyro roll: 1200°/s full-scale** (`1200/32768 ≈ 0.0366 °/s/LSB`);
- **accel: 256 LSB/g** (`g/256`), idle Z≈254≈1g ✅.

The correspondence of physical axes to fields is confirmed: pitch→26:27, yaw→18+20, roll→29:30.
Signs follow SDL (inverted). Implementation: `v1::parse_gyro` / `parse_accel` + tests.

> Important: the roll field has a fine scale (~0.0366), so even a small roll produces
> large raw numbers — this is not an error but a property of the scale (a source of
> confusion during the first interpretation).

## 6. Commands (V1)

Write `[0x05, cmd, …]` to iface 2; the response arrives in the 0x04 stream (command echo in byte 15).

- `0xEC` info — ✅ **confirmed on hardware** (12-byte request `[05 EC 00…]`,
  32-byte response, `byte15==0xEC`). The actual response of this unit:
  ```
  DeviceType=85  fw=0x6933  battery=4 (of 5)  cpu=2 (WCH CH573)
  connection=0 (dongle)  sensor=1  mac=6e:6d:10:38
  ```
  DeviceType **85** is within the expected V4P set (85/91/105). Battery is a level 0..5
  (not percent): 4 ≈ 80%. Implementation: `v1::device_info_request` / `parse_device_info`.
- `0x0F` rumble `[05 0F left right lt rt]` — ✅ **physically confirmed**
  (the user felt both motors + triggers, 2026-12-01). The packet is 6 bytes,
  no padding needed. Implementation: `v1::rumble_packet`, CLI `rumble <left> <right> --secs N`.
  **Vader 2/2 Pro (V1):** the motors auto-stop — a single packet produces only
  a short pulse at any strength/duration; the command must be refreshed every ~50 ms
  while rumble is active (daemon: `rumble_refresh_due`, modeled on Switch). Verified
  on hardware 2026-12-15: refreshing gives continuous adjustable rumble (both the 6- and 12-byte packets).
- `0xF2` (242) hardware function status / auto-sleep timer — ✅ **confirmed on
  hardware 2026-12-26** (Vader 4 Pro fw 6.9.3.3):
  - status read: `[05 F2 03 00…]` (15 bytes); the 32-byte reply is
    `04 ff f0 f2 03 <minutes> 00…`, filter `raw[0]==0x04`, `raw[1]!=0xFE`,
    `raw[3]==0xF2`, `raw[4]==3`; the timeout in minutes is **`raw[5]`** (the live
    reply changes exactly this byte; `raw[18]` is a varying nonce/checksum and is
    ignored; the SDK `data[7]` decode did not match this reply);
  - write: `[05 F2 02 <minutes> 00…]` (15 bytes; no checksum in `[4]`, the pad
    sends no ACK), allowed values: the 0–30 minute slider range (0 = never; all
    values 0..30 confirmed by read-back) and the official presets 60/180;
    confirmation is only the status read-back;
  - the pad answers a status read at most ~once per second — retries are spaced
    ≥1 s;
  - live-verified: all values 0..30 and the presets 60/180 read/write with
    read-back; at 1 min the pad
    sleeps after ~1–2 min idle (disconnects from USB, the daemon session ends)
    and wakes on a button press; the value survives sleep/wake and a daemon
    restart;
  - this is the f4/V4P DInput timer command; legacy `ReadAutoSleepPeriod`
    (f3/f3p/k2, different field) and the XInput commands
    (`UpdateSleepTimeCommandNewXInput` 5a a5, `SleepControllerCommandDInput`
    0xE4) are separate commands.
  - implementation: `crates/flydigi-proto/src/sleep.rs`,
    `crates/flystationd/src/sleep_op.rs`; CLI `device-config sleep-get/sleep-set`.
- `0x11` dongle version — ⚠️ pending.
- config blobs 235/234/231/229/51 — ⚠️ (Phase 5).

## 7. Open questions

1. ~~Interactive verification of the button map~~ — ✅ done 2026-12-01 (the SDL map is confirmed).
2. ~~Measuring the gyro scales + axis signs~~ — ✅ done: the SDL scales are confirmed.
3. ~~The `0xEC` response~~ — ✅ done: DeviceType=85, fw=0x6933, battery=4, dongle.
4. ~~Rumble `0x0F`~~ — ✅ physically confirmed (both motors + triggers).
5. BT mode behavior (the vendor interface is expected to be absent).
6. What the `37d7:3001` variant (padctl) is — it does not occur on this unit.

## 8. Linux integration (daemon, hiding)

- **The `flystationd` daemon**: passthrough (physical hidraw → virtual uinput pad),
  FF passthrough (FF_RUMBLE → `0x0F`), hotplug reconnection, shutdown on Ctrl-C/SIGTERM.
- **Hiding the physical device from SDL/Steam**:
  - ⚠️ On kernel **7.3.6-cachyos the `HIDIOCGRAB` ioctl has been removed** (it is absent
    from `linux/hidraw.h`; `0x40044801` → EINVAL). `HIDIOCREVOKE` (`_IOW('H',0x0D,int)`) is
    irreversible (the analog of EVIOCREVOKE for BPF/logind) and is not suitable for dynamic hiding.
  - Therefore the grab in `HidRaw::open` is **best-effort** (works on kernels with HIDIOCGRAB),
    while the primary hiding mechanism is **SDL ignore-hints via `environment.d`**:
    `SDL_GAMECONTROLLER_IGNORE_DEVICES=0x04b4/0x2412`, `SDL_JOYSTICK_HIDAPI_FLYDIGI=0`
    (as in flydigi-apex4-linux). Installed in `~/.config/environment.d/flystation.conf`;
    a re-login is required (or `systemctl --user import-environment …` + restarting Steam).
- **systemd user service**: `contrib/systemd/flystationd.service`.
- Virtual pad: uinput, Xbox layout + M1–M4/C/Z (BTN_TRIGGER_HAPPY1..6), FF_RUMBLE.
