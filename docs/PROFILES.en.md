# FlyStation Profiles

> English translation of [PROFILES.md](./PROFILES.md).

A profile is a TOML file with mappings, analog settings, layers, combos and rumble parameters. Examples live in `profiles/`: `default.toml`, `fps.toml`, `advanced.toml`.

## Gamepad type

The `device` field determines which connected gamepad the profile can be applied to:

- `device = "vader4pro"` — Flydigi Vader 4 Pro in DInput/V1 mode.
- `device = "xinput"` — a generic XInput Controller.
- `device = "switch-pro"` — Nintendo Switch Pro Controller (057e:2009, USB/Bluetooth HID).

A profile of a different type stays in the list and opens for viewing on its own gamepad's layout, but it cannot be applied to the connected hardware. Both the UI and the daemon enforce this restriction. If the pad changed mode (e.g. XInput → DInput), the profile can be re-bound with the "Привязать к подключённому" button in the preview or in the draft's changes row — the `device` field is updated to the connected type (see TROUBLESHOOTING).

The Switch Pro Controller has a Capture button and an IMU (gyroscope and accelerometer) but no M1–M4, C/Z or analog triggers: ZL/ZR are digital, so lt/rt only accept 0 or 255. Flydigi config and LED lighting are unavailable; the daemon enables the P1 player LED and HD rumble with two actuators.

## Active profile and auto-selection (2026-12-20)

When a device connects, the daemon immediately activates the first profile compatible with that connection type (profiles are scanned in alphabetical order of file names). If no compatible profile exists on disk, the daemon creates and saves a basic profile `<device>-basic` (e.g. `vader4pro-basic.toml`) — with no remapped buttons and default settings for that device type. The basic profile appears in the list and is applied automatically; on the next connection it is selected like any regular profile.

When the device or connection type changes (e.g. DInput → XInput), the active profile automatically switches to one matching the new type. If the editor has unsaved changes (a dirty draft), they are preserved and a warning about the device change is shown — auto-switching never discards your work.

The active profile is identified by its **file name** (stem), not by the `name` field inside the TOML: two files with the same `name` but different file names are different profiles. The "active" marker in the list and applying from the list both work by stem, so a profile can no longer be both "active" and "view-only". Applying a profile from the list loads it into the editor draft: a subsequent edit + "Apply" modifies that very profile instead of reverting to the previous draft.

**"Save" and "Apply" are independent (2026-12-20).** The Discard/Save/Apply buttons live at the bottom of the left block, above the service status, and appear on any change. "Apply" sends the settings to the gamepad but does **not save** them to the file; after applying, "Apply" disables (until the next edit) while "Save" and "Discard" stay active as long as there are unsaved changes. "Save" writes the profile to disk but does **not apply** it to the gamepad — "Apply" is still available after saving. "Discard" is active only when there are unsaved changes and restores the saved version of the profile.

## Multiple gamepads: active-pad switcher (2026-12-21)

FlyStation sees **all connected gamepads**, but the active output is always a
single one (not simultaneous independent mapping). When more than one pad is
connected, a **gamepad switcher** appears in the top bar:

- **Auto** — the daemon picks a pad by priority (Flydigi V1 → Switch → XInput →
  Sony), as before. This is the default.
- **a specific pad** — choose which pad is currently being configured and emits
  the virtual gamepad/mouse. The active pad is marked "· active"; identical
  models get a short path tail (or the XInput slot number) appended so you can
  tell them apart.

On switching, the current session ends, the daemon opens the chosen pad and
picks a profile for it by device type (see "Active profile and auto-selection").
Selecting the already-active pad does not restart the session. If the selected
pad is unplugged, the daemon falls back to auto-selection. With a single
connected pad the switcher is hidden — the UI is unchanged.

## Output standard

The `output_device` field sets which virtual gamepad the profile appears as to games. It is independent of `device`: any input can work as any output.

- `output_device = "xinput"` — a virtual Xbox 360 pad via uinput. The default value; old profiles without the field behave as before.
- `output_device = "switch-pro"` — a virtual Nintendo Switch Pro Controller (057e:2009) via uhid: report 0x30 with buttons, sticks and IMU, responses to host subcommands, host HD rumble is routed back to the physical gamepad.
- `output_device = "native"` — native mode: no virtual pad, the physical gamepad's grab is released, and games see it in its original standard (for the Vader 4 Pro in DInput — DirectInput). The profile only adds keyboard and mouse on top: `key`, `mouse` assignments, macros, zones, gyro→mouse. Gamepad button assignments (`button`) do not reach games in this mode, and the original button keeps working as usual — remapping does not suppress its native action. For the Vader 4 Pro the daemon automatically returns the game interface to the hid-generic driver via the root helper `flystation-hid-switch` (installation — `contrib/helper` + `contrib/sudoers.d`; the daemon user must be in the `flystation` group) and unbinds it again when leaving native; without the helper installed, keyboard and mouse work but games will not see the physical gamepad. Important: a static SDL ignore kills native mode — SDL/Steam read `SDL_GAMECONTROLLER_IGNORE_DEVICES` from the environment at process start. The current `contrib/environment.d/flystation.conf` does not contain Flydigi (they are hidden by udev interface unbinding, which is compatible with native); if an old version of the config with `0x04b4/0x2412`/`0x37d7/0x3001` in the ignore list is installed, update it and log out and back in. For Switch Pro the `0x057e/0x2009` entry remains (grab+ignore hiding), so native on Switch requires removing it manually — the daemon warns in the log when ignore interferes with native.

Other values are rejected by validation. The daemon recreates the virtual pad when applying a profile with a different output standard. For `switch-pro`, access to `/dev/uhid` is required (a rule in `contrib/udev/70-flystation.rules`); if there is no access, the daemon stays on the current output, logs a warning and retries every 5 seconds.

Target-button lists in the editor (actions, combos, zones, radial) are filtered by output standard: the Switch Pro output has `CAPTURE` but no M1–M4 and C/Z; ZL/ZR are digital (pressed at `lt`/`rt` values of 128 and above). Switch names are allowed as targets: `L`, `R`, `ZL`, `ZR`, `PLUS`, `MINUS`, `HOME`, `CAPTURE`.

## Basic structure

```toml
name = "default"
device = "vader4pro"
rumble_level = 100

[analog.left_stick]
deadzone = 0.08

[[layers]]
name = "base"

[layers.map.M1]
type = "key"
code = "KEY_LEFTSHIFT"
```

`rumble_level` — the profile's overall rumble level from 0 to 100%. The default is 100. It scales game FF rumble and combo rumble after the profile is applied; the test in the "Rumble feedback" panel applies the draft level immediately.

## Layers and actions

Layers are described by `[[layers]]` blocks. Inside a layer, `layers.map.<BUTTON>` sets the button's action, and `layers.activators.<BUTTON>` sets the activator (single/double/triple/long/start/release and others). The examples use the actions `key`, `button`, `mouse_button`, `turbo`, `combo`, `shift` and `radial`.

A Shift action holds the target layer while the button is pressed. Slots are switched via `[[slot_hotkeys]]`, and button combinations via `[[shortcuts]]`.

A detailed layer guide (chain/nesting semantics, zone Shift, resets on layer change, UI management, the 10-layer limit, FAQ) — [LAYERS.en.md](LAYERS.en.md).

One button can have multiple actions on different activators: the main action (`layers.map` + an optional `layers.activators.<BUTTON>`) plus extra bindings `[[layers.activator_bindings]]` — each with its own activator kind (`single`/`double`/`triple`/`long`/`release`), window/threshold parameters and action. A binding firing launches its action as a 50 ms pulse, like the main action with a legacy activator. One activator kind per button is occupied by only one binding (the main action with a non-Start activator counts as an occupied kind); Start is not set for bindings (it is the main action), Shift is not supported in bindings. A binding's button must have a main action in `map`.

```toml
[[layers]]
name = "base"

[layers.map.M1]
type = "key"
code = "KEY_A"

[[layers.activator_bindings]]
button = "M1"
kind = "double"
window_ms = 300
long_ms = 500
action = { type = "key", code = "KEY_R" }

[[layers.activator_bindings]]
button = "M1"
kind = "long"
long_ms = 800
action = { type = "toggle", code = "BTN_EAST" }
```

## Analog settings and zones

For sticks and triggers you set `deadzone` (the inner deadzone), `outer_deadzone` (optional, default 1.0 — disabled), curves and zones. The inner zone zeroes the input below its threshold; the outer zone gives full scale (0..255/±32767) at/above its threshold; between the thresholds the travel is stretched linearly, then the curve is applied. The outer must be strictly above the inner and at most 1.0 (checked by validation). In the UI this is one slider with two handles: left — inner, right — outer (2026-12-19). Sticks additionally have `filtering` (-1.0..=1.0, default 0 — off): >0 — smoothing (an EMA low-pass, time constant up to 150 ms, independent of the report rate) that suppresses stick noise/tremor at the cost of a small lag; <0 — velocity emphasis ("jitter": out = raw + k·(raw − previous raw), k up to 1) — a snappier, more precise but noisier signal; 0 — raw passthrough. This is an analog of the GameSir Nexus RC-filtering slider (jitter↔smooth); artificial micro-jitter (dither) is NOT injected — that variant became an aim-assist exploit and was removed by the vendor. Filtering is applied to the raw signal before the deadzone and curve; stick zones see the filtered signal, the radial menu always uses the raw right stick. A stick or trigger zone fires in the `min..max` range and can include up to three mappings — all button actions are available in string form: holding a target `key:KEY_W`, `button:B`, `mouse:BTN_LEFT`; repeat `turbo:<Hz>:<target>` (e.g. `turbo:10:mouse:BTN_WHEEL_UP`); latch `toggle:<target>`; chord `chord:<target>+<target>+…` (2–4 targets); macro `combo:<name>`; layer `shift:<layer>`; radial `radial:<name>`; rumble `rumble:<pattern name>`; the gyro master switch `gyro_toggle`, `gyro_on`, `gyro_off`. Semantics: hold and combo are active while the input is in the zone; Turbo repeats the target at the frequency; Toggle switches on entering the zone and stays latched outside it; macro and gyro fire on entering the zone; Shift holds the layer in the zone; Radial opens in the zone (sector — with the right stick) and fires on leaving the zone; Rumble plays the pattern on entering the zone and stops on leaving it (a finite pattern may end earlier) — this also works on the Vader 2 analog triggers, which give no digital RT/LT edge (2026-12-21). Layer/combo/menu/pattern names in zones must exist in the profile (checked by validation); a global-library pattern is resolved into `rumble_patterns` on apply, exactly like button rumble bindings.

An example of zones and curves — `profiles/advanced.toml` and `profiles/fps.toml`.

## Combos and macros

A combo is described by a `[[combos]]` block and `[[combos.steps]]` steps:

```toml
[[combos]]
name = "ult"
repeat = 1

[[combos.steps]]
type = "press_key"
code = "KEY_R"

[[combos.steps]]
type = "pause"
ms = 80

[[combos.steps]]
type = "release_key"
code = "KEY_R"
```

Uniform validation limits: `repeat` — 0..=1000, pause — up to 60000 ms. `repeat = 1` means one pass, `repeat = 0` — repeat until the combo is stopped. The sliders in the UI are narrower; manual input is limited by the same validation maxima.

Step types: `press_button`, `release_button`, `press_key`, `release_key`, `press_mouse`, `release_mouse`, `stick`, `trigger`, `pause`, `rumble`.

## Rumble patterns

A rumble pattern is a named sequence of pulses and pauses that is assigned **on top of any button mapping** (without replacing the action): for example, right trigger → LMB + weapon recoil. It is described by `[[rumble_patterns]]` blocks and `[[rumble_patterns.steps]]` steps:

```toml
[[rumble_patterns]]
name = "recoil"
looped = true            # loop: repeat while the button is held

[[rumble_patterns.steps]]
type = "rumble"
left = 230               # left motor strength 0..=255
right = 230              # right motor strength 0..=255
left_trigger = 0         # trigger motors (Vader 4 Pro only)
right_trigger = 0
duration_ms = 60         # pulse duration 1..=10000 ms

[[rumble_patterns.steps]]
type = "pause"
ms = 45                  # pause 0..=60000 ms
```

There are only two step types: `rumble` (per-motor strengths + duration) and `pause`. `looped = true` — the pattern repeats while the source is active; `false` — one pass. In the UI a single "strength" slider writes `left = right`; the advanced mode edits all four motors (LT/RT are visible only on the Vader 4 Pro).

Binding to a button is set in the layer with the `[layers.rumble]` map (parallel to `map` and `activators`):

```toml
[layers.rumble]
RT = { pattern = "recoil", mode = "while_held" }
M3 = { pattern = "shot", mode = "while_held" }
```

Modes: `while_held` — play/loop while the button is held, stop on release (automatic-weapon recoil); `toggle` — press to start, press again to stop. A button may have no action in `map` — then rumble is its only effect; usually, though, it is added to an existing action. The `pattern` reference must exist in the profile's `rumble_patterns` or in the global library.

**The global library.** Patterns are stored in the daemon's shared library (`~/.config/flystation/rumble-patterns.toml`, on Windows `%APPDATA%\flystation\rumble-patterns.toml`) and are available to all profiles. The "Rumble patterns" panel in mapping manages the library (create/edit/save/delete) and the preview ("Preview"/"Stop", a loop plays until Stop). When applying a profile the daemon resolves the `layers.rumble` references against the library; `[[rumble_patterns]]` embedded in the profile override library ones by name (portability). Assigning to a button — the layout inspector, the "Rumble on press" block. Example: `profiles/fps.toml` (recoil on RT and M3).

**Bundled patterns (2026-12-19).** The app ships a 12-pattern default library (`assets/rumble-patterns.toml`): `pistol`, `rifle` (looped), `burst` (3-round), `shotgun`, `sniper`, `machinegun` (looped), `explosion`, `heartbeat` (looped), `engine` (looped), `phone` (looped), `notify`, `sword`. The daemon seeds them into the user's library **once per name**: patterns the user deleted or replaced are never resurrected (the `seeded` marker list in the library file). A pattern has an optional `description` field — a short text shown in the library list and editable in the panel.

Pattern rumble travels the same path as combos and game FF: the daemon's mixer → the physical gamepad. It works in all modes with rumble (Flydigi V1, Switch Pro, Sony, XInput, native); V1 motors are refreshed every 50 ms (auto-stop), so the rumble is continuous.

## Radial menus

Radial menus are described by `[[radial_menus]]` blocks, each with 2 to 8 sectors. Sector 0 is up, the rest go clockwise. A sector's target is set by the string `key:<code>`, `button:<button>`, `mouse:<button>` or `combo:<macro name>`:

```toml
[[radial_menus]]
name = "quick"

[[radial_menus.sectors]]
label = "Up"
target = "key:KEY_1"

[[radial_menus.sectors]]
label = "Right"
target = "key:KEY_2"

[[radial_menus.sectors]]
label = "Down"
target = "key:KEY_3"

[[radial_menus.sectors]]
label = "Left"
target = "key:KEY_4"
```

A menu is assigned to a button with the `radial` action:

```toml
[layers.map.M1]
type = "radial"
menu = "quick"
```

The menu is open while the source button is held. The sector is selected with the right stick (deadzone 0.5); on button release the sector's action fires as an 80 ms pulse, and a `combo:` target launches the macro. The open menu and the selected sector are shown as a wheel in the FlyStation window. The menu editor is the "Radial" panel in the mapping section.

Sector selection is computed from the **raw** right stick: the profile's `deadzone`, axis inversion and curves do not affect it — the only threshold is the menu's own 0.5 deadzone (2026-12-13 audit, P3-3). This way the menu opens predictably regardless of aiming settings; if the right stick drifts heavily at rest, a sector may be selected spontaneously — this is fixed by device calibration, not by the profile's deadzone.

## Gyro and mouse

The `[gyro]`, `[gyro.flick]`, `[gyro.virtual_gyro]`, `[mouse_to_stick]` blocks describe gyro aim, flick stick, virtual gyro and mouse→stick conversion. Stick→mouse conversion is configured independently for each stick with the `[stick_to_mouse.left]` and `[stick_to_mouse.right]` blocks (enabled, sensitivity_x/y, deadzone, invert_x/y); enabled sticks sum their contributions to cursor movement. The old flat `[stick_to_mouse]` format with a `source` field is migrated to the specified stick on load. A full example — `profiles/advanced.toml`. In XInput mode gyro and LED are unavailable in hardware, so the corresponding settings do not apply to XInput profiles. On the Switch Pro, gyro is available via the IMU of the standard 0x30 report and works with the same `[gyro]` settings; it has no Flydigi LED config. In `[gyro]`, the `invert_x` and `invert_y` fields invert the horizontal and vertical channels of gyro aim, and `invert_z` inverts roll (the third axis) in the output gyro. With `target = "stick"` you additionally set: `stick_side` (`left`/`right`, default `right` — flick stick follows the same side), `stick_merge` (`replace` — gyro fully owns the stick; `add` — added on top of the physical stick with a circular clamp), `stick_filter` (-1.0..=1.0, dt-based jitter↔smooth like the sticks: suppresses micro-motion noise), `stick_deadzone` (0.0..=0.3, deadzone in deflection units) and `stick_curve` (0.3..=3.0, response exponent: <1 — higher small-movement sensitivity). Small-movement precision (2026-12-21, redesigned after owner feedback — the effect is now perceptible across the ENTIRE 0..1 range): `stick_precision` (0.0..=1.0, default 0 — unchanged behavior) acts on the whole gyro→stick chain. The Vader 4 Pro sensor quantizes pitch/yaw in ~2.2 °/s steps (72000/32768 per LSB), and the default 3 °/s deadzone sits above that step, zeroing the finest real turn before `stick_curve` can boost it. With `stick_precision > 0`: (1) the effective **input** deadzone `deadzone_dps` drops by up to 90% and the hard gate becomes a wide smooth soft-knee ramp; (2) a **micro-gain** in deflection space boosts small deflections (≤0.04) by up to 4× at 1.0, fading smoothly to unity by 0.12 — large motions are untouched (this is what makes the top of the slider perceptible: lowering the gate alone saturated above ~0.1); (3) the deflection deadzone `stick_deadzone` is also lowered by up to 90% so it does not re-swallow the recovered fine step. The front smoothing then averages the zero-mean rest noise. Stick target only; the mouse path is unaffected. The trade-off at high values is more rest noise (averaged by `smoothing`/`stick_filter`); for the finest aim lower `deadzone_dps` alongside `stick_precision`. The honest limit: software cannot create resolution below the sensor's ~2.2 °/s step — it recovers and boosts the small step the deadzone clipped. All fields are optional; without them the behavior is unchanged. The stick channel **in the game** is additionally compensated (2026-12-20): `game_deadzone` (0.0..=0.5, default 0) additively cancels the game's own stick deadzone, and `game_curve` (1.0..=3.0, default 1) inverts the game's response curve — together they restore a 1:1 velocity→velocity mapping for the small movements the game would otherwise swallow. The final deflection is g = sign(d)·(game_deadzone + (1−game_deadzone)·|d|^(1/game_curve)); at d=0 the output is exactly 0 (no rest drift). When using `game_deadzone`, keep `stick_deadzone` = 0 (they act in opposite directions). UI presets: "console" ≈ 0.15/2, "linear" ≈ 0.05/1. The `smoothing` field is now dt-based (anchored to a 1000 Hz reference frame): the feel no longer depends on the report rate (100/200/1000 Hz); `smoothing = 0` is raw/minimum latency. Compensation limit: the game's maximum turn speed and stick ramp-up cannot be inverted — for reference precision in "mouse" games, gyro→mouse remains the gold standard.

## Profile validation

Before applying, the profile passes engine validation: device type, combo limits, `rumble_level`, key/mouse-button codes and layer structure. If the profile is too large for the IPC limit, the client rejects the request before sending with a clear error; in that case reduce the number of macro steps or split the profile.
