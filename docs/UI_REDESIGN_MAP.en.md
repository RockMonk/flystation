> English translation of [UI_REDESIGN_MAP.md](./UI_REDESIGN_MAP.md).

# FlyStation UI redesign: map of "backend capability → screen/control"

Audit performed on 2026-12-11 against the crates' public APIs. Statuses:
**E** — implemented in the backend and available via IPC; **P** — partial
(exists in the core/CLI but there is no IPC/UI path); **A** — absent
(capability-driven: the section is hidden or the control shows the reason
instead of invented data).

The UI's single access point to the backend — `adapter::DeviceBackend` (the
`DaemonBackend` implementation on top of `ipc_client`; for tests —
`MockBackend` with the same `DaemonStatus`/`LiveState`/`Profile`/
`MotionSettings` types).

## Data core (the actual structures the UI is built on)

| Structure | Source | What it gives the UI |
|---|---|---|
| `Profile` (TOML, deny_unknown_fields) | `input-engine::profile` | layers, activator buttons, combos, radial, gyro, stick-to-mouse, mouse-to-stick, `rumble_level`, `output_device`, slots/shortcuts |
| `Layer { map, activators }`, `Action` | `input-engine::profile` | Button/Key/Shift/Combo/Radial/Gyro*/Turbo/Toggle/MouseButton/Chord |
| `ActivatorConfig { kind, window_ms, long_ms }` | `input-engine::activators` | Start/Single/Double/Triple/Long/Release |
| `Curve` Linear/Exponential/Custom(points) | `input-engine::analog` | stick/trigger curves (piecewise-linear, not Bézier) |
| `StickSettings/TriggerSettings`, `AnalogZone` | `input-engine::analog` | deadzone, Low/Med/High zones + direction, zone mappings |
| `GyroSettings`, `FlickStickSettings`, `VirtualGyroSettings` | `input-engine::gyro` | activation Always/Hold/Toggle, target Mouse/Stick, invert, smoothing |
| `Combo { steps, repeat }`, `ComboStep` | `input-engine::combos` | Press/Release Key/Button/Mouse, Stick, Trigger, Pause, Rumble, Break; repeat 0=∞..1000 |
| `DeviceState`, `ALL_BUTTONS` (25) | `flydigi-proto::state` | canonical button names, hat |
| `DeviceConfig`/`LedConfig` blobs | `flydigi-proto::config` | LED steady/streamlined, device curves, motors — writing only via the daemon under the safety model |
| `DaemonStatus { frames_hz, latency_p50/p95/max }` | `flystation-ipc` | status bar: polling Hz, latency ms |
| `LiveState { buttons, hat, lx..rt, gyro, accel, battery, active_layer, radial_menu }` | `flystation-ipc` | live input, tester, gamepad navigation of the UI |
| `DeviceInfo { firmware, battery, connection, mac }` | `flystation-ipc` | the device hero card |
| `Request` (17 kinds) | `flystation-ipc` | Ping/Status/DeviceInfo/Profile×6/Motion×2/LiveState/Led×3/DeviceBlob×2/InputEvents/OutputMute/Rumble |
| `PadModel` Xbox360 (implemented), XboxOne/DS4/SwitchPro (see P) | `vdev`+`platform` | virtual pad; the profile's `output_device` xinput/switch-pro/native |

## Map: capability → screen

| Backend capability | Status | Screen/control in the new UI |
|---|---|---|
| USB/BT/dongle connection, hotplug, reopening | E (daemon) | Hero "Device": status + onboarding when absent; status bar |
| Passthrough + exclusive grab, FF-passthrough | E (daemon) | "Device" section / virtual controller: output type from the profile (`output_device`) |
| Remap button→button/key/mouse, unmap | E | "Buttons": render + inspector + picker (tabs per `ActionKindChoice`) |
| Key capture (keyboard/mouse events) | E | "Buttons"/combos: `layout_key_capture`, `keymap.rs` |
| Activators Start/Single/Double/Triple/Long/Release | E | "Buttons": `ActivatorConfig` editor |
| Turbo 1–50 Hz (`Action::Turbo`, rate from the profile) | E | "Buttons": Turbo activator with a frequency slider |
| Toggle/Hold target | E (`Action::Toggle`) | "Buttons" |
| Shift layers (Layers, MAX_LAYERS=10), jump/toggle to a layer | E | "Buttons": layer tabs `layer_strip`, `Action::Shift` |
| Layer activator: holding a button | E (while Shift is held) | "Buttons": Shift assignment |
| Radial menu 2–8 sectors, selection with the right stick | E | "Macros"→Radial panel + overlay from LiveState |
| Combos/macros: steps, pauses, repeat, recording from the pad and keys (output mute) | E | "Macros": timeline list of steps, recording, mute indicator |
| Drag-reorder of steps, random jitter ±ms per step | A | Timeline: up/down buttons; jitter — no field in `ComboStep` |
| Stick deadzone inner/outer, curves, zones (Low/Med/High+direction) | E | "Sticks": `AnalogSettings` editor, zones |
| Stick as mouse / stick as WASD | E (`StickToMouseSettings` — independent left/right stick settings) / P (WASD — via zones/combos) | "Sticks": stick-to-mouse for the selected stick; a WASD zone preset |
| Mouse→stick | E | "Gyro & mouse" |
| Triggers: deadzone, zones, analog↔digital (digital LT/RT — buttons) | E | "Triggers" (Analog panel, Trigger L/R control) |
| Hair trigger, soft/full-pull two actions | P (trigger zones = two actions; no dedicated hair-trigger field) | "Triggers": soft/full zones |
| DualSense adaptive triggers (Resistance/Vibration/Bow) | A | Section hidden capability-driven (no DualSense backend) |
| Gyro→mouse/stick, flick stick, virtual gyro, inversions, smoothing | E | "Gyro": `MotionSettings` + advanced |
| Gyro activation: always/button-hold/button-toggle | E | "Gyro" |
| Gyro activation by trigger / touchpad touch | A (no fields) | not shown |
| Stick calibration (wizard center→rotation→bounds) | P (Switch: the daemon reads SPI calibrations; no IPC/UI write path) | "Sticks": drift detection at rest + warning; writing — CLI/demon |
| Stick drift detection at rest | E in the UI (LiveState at rest) | "Sticks": warning on non-zero rest values |
| Swap L/R sticks | A (no field in `StickSettings`) | not shown |
| Rumble: overall profile level, L/R/LT/RT motor test | E | "Rumble": `rumble_level` + test pulses |
| HD rumble (Switch) | E (protocol) | "Rumble": presets via the same test |
| LED: steady/streamlined, color, brightness, speed (safety model) | E (Vader V1) | "Lighting" |
| RGB zones per-zone, HSV picker with a hue square, Breathing/Wave/Reactive effects | P (device: mode+groups+units; UI: steady/streamlined + hex) | "Lighting": hex + preset swatches; per-zone/effects shown as the blob allows |
| Lightbar = battery/layer indicator | P (`LedConfig` data exists; layer indicator mode — doesn't) | "Lighting": battery — via steady color manually |
| Profiles: list, apply, duplicate, export/import (TOML), delete | E | "Profiles" |
| Profile deletion with an undo toast | E in the new UI (TOML in the toast → SaveProfile) | "Undo" toast |
| Drag&drop of a profile file into the window | A (iced FileDropped not subscribed) | Import via a path field (the existing path) |
| Auto-profiles by exe/path/window, priority | A (README: phase 6b not done) | section hidden until the backend exists |
| Onboard device memory slots 1–4 | P (there are host `slot_hotkeys` 1..4 — profile switching by hotkey, not pad memory) | "Profiles": hotkey slots; writing to device memory — none |
| WASD/Fighting/Platformer layout presets | E (`preset_profile` in layout) | "Buttons": presets |
| Assignment conflicts (two elements on one action) | E (`find_conflicts`, inline) | "Buttons"/"Bindings list" |
| Draft undo/redo ≥50 (exactly 50, MAX_UNDO_STEPS) | E | Topbar Undo/Redo + Ctrl+Z/Y |
| Dirty-tracking, Apply/Save/Revert, optimistic rollback | E (draft + the daemon validates; on error the draft remains) | Apply-bar |
| Input tester: buttons+raw, Hz, latency | E (`LiveState`, `DaemonStatus`) | "Tester" (Mapping panel): button grid, raw coordinates, 10 s CSV recording → export |
| Gyro graphs in the tester | P (gyro/accel exist in LiveState; the graph — numbers + a roll indicator) | "Tester": raw gyro/accel |
| Device firmware (firmware update) | A (neither protocol nor IPC) | Hero: firmware version from `DeviceInfo`, no update button |
| Polling rate selector 125/250/500/1000 | P: Flydigi has no stream-rate setter (the rate is set by the connection: dongle ~1000, wired ~500 Hz); the daemon can do host polling at 125/250/500/1000 (thinning the V1/XInput stream, last report of the period) via IPC `SetPollingRate` | Settings → "Gamepad polling rate" (segment only when the capability exists; XInput/Switch — measured value + explanation); the status bar and hero show the measured `frames_hz` and the target |
| Hardware XInput/DInput/Switch mode | A (the pad sets the mode itself; the UI only shows the connected kind) | Hero: current device kind |
| Auto-sleep, quick device toggles | P (V4P sleep timer: DInput command 242; Vader 4 Pro only; quick toggles — only the profile rumble level) | "Settings" page: "Gamepad sleep timer" card for Vader 4 Pro — 0–30 min slider (0 = never), written on slider release; implemented and verified 2026-12-26 |
| Factory reset | P (CLI device-config restore; no UI button) | "Lighting"/diagnostics text about the CLI |
| Global remap pause | P (`SetOutputMute` — temporary mute with protective release by the daemon after 10 s) | Topbar toggle with an honest label "Output pause" + a hotkey from settings |
| Command palette Ctrl+K | E in the new UI (search over shell actions) | overlay |
| Gamepad navigation of the UI (D-pad focus, A select, B back) | E in the new UI (LiveState buttons, section focus index) | all screens |
| i18n RU/EN live | E for the UI: shell, page bodies, help text, tray, and UI messages switch instantly without a restart; daemon/profile-validation diagnostic errors may remain in Russian | Settings → Language |
| Dark/light theme, accent | E for the theme; the accent is fixed by the palette | Settings |
| Tray, app autostart, close behavior, auto-updates | A (autostart exists only for the daemon service, not the app) | Settings: daemon service |
| Diagnostics: logs, report export | E (log tail in Settings) | "Settings" |
| Remembering window size/position | A (iced window settings are not persisted) | — |
| "Virtual controller" screen (driver status, "hide physical") | P: output is set by the profile's `output_device`; exclusive grab is done by the daemon; no Windows driver status (Phase 9) | "Device": output selector |

## Design system (implemented in `theme.rs`)

Tokens exactly per the prompt: bg #0B0E14, surface #12161F,
surface2 #1A2029, overlay #202836, border #2A3342, border_hover #3A4658,
accent #22D3EE, accent2 #7C5CFF, success #34D399, warning #FFB020,
danger #FF4D5E, info #60A5FA, text #E8EDF5, text_dim #9AA7B8,
text_muted #5C6B7F; Shift1–4 layers #F472B6/#A78BFA/#FBBF24/#34D399.
The light theme — a derived palette with dark text (AA contrast).
Fonts Inter + JetBrains Mono are embedded in the binary (`Application::font`);
monospace — for ms/Hz/%/hex (the `theme::MONO` token).
Scrollbars: `scrollable::Style` width 8, thumb=border_hover, hover=accent.
Radii 8/12/16, control heights 32/36/40, sidebar 232, topbar 56, statusbar 28.
Breakpoints: <1200px the inspector goes below the render; <900px sidebar-rail 64px.
