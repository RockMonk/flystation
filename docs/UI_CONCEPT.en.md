> English translation of [UI_CONCEPT.md](./UI_CONCEPT.md).

# FlyStation UI Concept ("UI 2.0")

Status: **approved by the user on 2026-12-04**, being implemented (phase 6c).
Basis: reWASD as a reference (not a copy), the current phase 6 GUI (8 tabs),
user feedback: the screens are overloaded with settings, the pad diagram is
drawn poorly (C/Z not in their places), support for open standards
(XInput, DS4, Switch Pro, DualSense) is needed, with auto-detection and
vector artwork.

---

## 1. Problems with the current UI

| Problem | Consequence |
|---|---|
| 8 equal tabs ("Layout", "Sticks & triggers", "Gyro & mouse", "Combos"…) | The user doesn't know where to configure what; related settings are scattered |
| All settings shown at once | Overload: the sticks/triggers and gyro screens are endless sheets of parameters |
| Pad diagram — crude circles on canvas, C/Z not in their places | The device isn't recognizable, no trust in the tool |
| No visual link "button on the pad → its assignment" | You have to memorize the layout as text |
| Lighting is mixed with device config in one tab | The LED editor — a frequent operation — is buried among technical settings |
| The UI is tied to the Vader 4 Pro | Other gamepads (phase 8/8a) would require reworking the screens |

## 2. Principles

1. **One workspace instead of eight tabs.** The main window is "pad +
   inspector": click an element on the vector artwork → a panel with its
   settings on the right. Like reWASD, but cleaner.
2. **Progressive disclosure.** By default — essentials only (what's assigned,
   deadzone, sensitivity). Activators, zones, curves, smoothing — behind an
   "Advanced" button in the inspector. No endless parameter sheets.
3. **Everything is live.** Press a physical button — it lights up on the
   artwork and is selected in the inspector automatically. Move a stick — you
   see the curve and the response point. Apply an LED — you see the glow on
   the artwork before and after writing.
4. **Device-agnostic.** The UI is built from the device's `Capabilities`
   (which buttons, sensors, LED zones exist). Sections and artwork elements
   appear/disappear automatically. A new pad = SVG artwork + driver, no screen
   edits needed.
5. **Hardware safety is visible.** Any write to the device — progress, a
   backup indicator, read-back confirmation, a rollback button. Never just an
   "Apply button" without feedback.
6. **Visual calm.** Dark theme, one accent color, an 8 pt grid, cards without
   heavy shadows, our own vector iconography.

## 3. Device model and open standards

### 3.1 Physical devices (input)

| Class | Examples | How we detect it | Status |
|---|---|---|---|
| Flydigi native | Vader 4 Pro (dongle/wired DInput) | VID/PID + usage page 0xFFA0, V1 driver | ✅ available |
| Other Flydigi | Vader 3 Pro, Apex 3/4/5/6, Direwolf | V1/V2 drivers | phase 8 |
| **XInput** | Xbox 360/One/Series, clones | standard XInput HID descriptor | **8a (new)** |
| **DS4** | DualShock 4 (USB/BT) | VID 054C + PID table | **8a** |
| **DualSense** | DualSense / Edge | VID 054C PID 0CE6/0DF2 | **8a** |
| **Switch Pro** | Pro Controller, clones | VID 057E PID 2009 | **8a** |
| Generic HID | any unknown pad | descriptor heuristics + calibration wizard | 8a+ |

The architecture is already ready for this: a shared `DeviceState` + separate
protocol modules (the engine knows nothing about the pad model). Missing:
generic drivers for the standard protocols, per-model maps and calibrations,
`Capabilities` in the IPC `DeviceInfo`.

Special features of the standards (don't block basic remapping):
- DS4: lightbar (LED zone), gyro, touchpad;
- DualSense: adaptive triggers (special protocol), lightbar, gyro;
- Switch Pro: gyro, HD rumble (special protocol);
- XInput: basic set only (no gyro/LED).

### 3.2 Virtual devices (output) — "what the game sees"

Selector in the profile header: **Xbox 360 (XInput) · DS4 · DualSense ·
Switch Pro · keyboard+mouse only**. Hints: "Steam gyro aim requires
DS4/Switch", "most games expect Xbox".

Status: currently `vdev::create_pad` ignores `PadModel` — in practice only an
Xbox-like evdev pad is created. DS4/Switch/DualSense via **uhid** is a separate
task ("Virtual standards"); it's listed under phases 2/4 in the plan matrix
but not implemented. The selector will appear in the UI right away, with
unavailable options marked "coming soon" until implemented.

### 3.3 Answer to the question "is this stage 8?"

- Phase 8 in the plan is **other Flydigi pads**. Support for
  XInput/DS4/Switch/DualSense as physical devices is a new scope, carved out
  as **phase 8a "Generic pads"** (generic drivers + maps + SVG artwork). Do it
  after UI 2.0: the concept is already device-agnostic, no UI rework needed.
- Virtual DS4/Switch/DualSense (uhid) is **not phase 8** but a separate core
  task worth taking on before/in parallel with UI 2.0 (the output selector
  needs a real implementation).
- The redesign itself is **phase 6c "UI 2.0"**, before phase 7 (packaging), so
  that v0.1 ships with the new interface from the start.

## 4. Navigation and information architecture

### 4.1 Window frame

```
┌────────────────────────────────────────────────────────────────────────┐
│ ⬡ FlyStation      [Profile: Shooter — gyro ▾] [Slot 1▾]   ● Daemon ⟳ │  ← header
├──────────┬─────────────────────────────────────────────────────────────┤
│ DEVICE   │                                                             │
│ ┌────────┐│                                                             │
│ │🎮 V4P  ││                                                             │
│ │▮▮▮▯ 78%││            ACTIVE SECTION                                   │
│ └────────┘│                                                             │
│ + other   │                                                             │
│──────────│                                                             │
│ 🏠 Overview│                                                            │
│ 🎯 Mapping │                                                            │
│ 📁 Profiles│                                                            │
│ 🔧 Device                                                               │
│ ⚙ Settings │                                                            │
├──────────┴─────────────────────────────────────────────────────────────┤
│ status bar: applied ✓ / draft modified / LED write 43%…                │
└────────────────────────────────────────────────────────────────────────┘
```

- **Left panel (5 sections instead of 8 tabs):**
  1. **Overview** — device dashboard and quick actions.
  2. **Mapping** — the main workspace (absorbs "Layout", "Sticks &
     triggers", "Gyro & mouse", "Combos").
  3. **Profiles** — library, presets, slots, import/export.
  4. **Device** — hardware: info, lighting, hardware curves, rumble,
     backups, diagnostics.
  5. **Settings** — application, daemon, hotkeys, theme, language.
- **Device switcher** above the sections: cards for connected pads
  (thumbnail artwork, name, battery, connection type). Clicking switches the
  entire UI context to that pad. "+ other" — connection/calibration wizard.
- **Header:** active profile selector, quick slots 1–4, daemon indicator,
  "Apply" button (appears when the draft has changes).
- **Status bar:** result of the last operation (applied/error/device write
  progress), clickable → log.

### 4.2 What moved where

| Current (8 tabs) | Becomes |
|---|---|
| Overview | Overview (thoroughly reworked) |
| Layout | Mapping → click a button |
| Sticks & triggers | Mapping → click a stick/trigger |
| Gyro & mouse | Mapping → click the gyro chip / inspector tab |
| Combos | Mapping → "Combo" action type + combo library (drawer) |
| Lighting & device | Device → lighting (first-class) + hardware |
| Profiles | Profiles (+ presets) |
| Settings | Settings (+ diagnostics/logs) |

## 5. Screens

### 5.1 Overview (landing)

Goal: understand "what's connected, what's active, is everything working" in
2 seconds.

- **Device card:** large vector pad artwork (live press highlighting), name,
  fw, battery, connection (dongle/wired/BT), mode.
- **Active profile:** name, slot, "Change" button, mini-summary ("12 remaps,
  2 combos, gyro→mouse").
- **Quick actions:** rumble test, LED mode change (presets), slot switching,
  "Open mapping".
- **Health:** daemon running, latency (ms), recent errors (if any).
- Empty state (no pad connected): friendly instructions "connect the
  dongle/cable", a list of supported devices, a diagnostics button.

### 5.2 Mapping — the main workspace

```
┌───────────────────────────────────────────────────────────────────────┐
│ Layers: [Base] [Shift: Aim] [+]        Output: [Xbox 360 ▾]  [Apply] │
├──────────────────────────────────────────────┬────────────────────────┤
│  View: [Top] [Back]                          │  INSPECTOR: button A   │
│                                              │  ────────────────────  │
│        ╭──────────────────────╮              │  Action:               │
│        │   VECTOR PAD         │              │  [Pad button ▾]        │
│        │   (live highlight,   │              │  [BTN_SOUTH        ]   │
│        │    assignment badges)│              │                        │
│        ╰──────────────────────╯              │  ▸ Advanced            │
│                                              │    (activators, turbo, │
│  [Combos: 3]  [Gyro: on]  [Sticks: 2 curves] │     toggle, zones…)    │
│   ← summary chips, click opens its mode      │                        │
└──────────────────────────────────────────────┴────────────────────────┘
```

- **Layer strip** at the top: Base + Shift layers (up to 10), "+" — a new
  layer; switching layers changes the badges on the artwork. The active layer
  is highlighted.
- **Pad artwork:** top/back view (rear M1–M4, C/Z in their real positions).
  Every element is clickable; physically pressed ones are highlighted with
  the accent; mapped ones carry a mini assignment badge (key/button glyph /
  combo icon). Unmapped ones are neutral.
- **Inspector (right panel, contextual):**
  - **Button:** action type (Pad button / Key / Mouse / Combo / Shift layer /
    Mute / Swap), target selection (searchable list + "capture by pressing" —
    already exists), "Advanced": activators (single/double/triple/long/start/
    release), turbo rate, toggle.
  - **Stick:** deadzone (visualized on the circle), response curve (graphical
    editor — curve_view already exists), mode (normal / →mouse / zones),
    "Advanced": zones with up to 3 mappings, anti-deadzone, smoothing.
  - **Trigger:** deadzone/curve, mode (analog / digital / zones), hair-trigger.
  - **Gyro:** on/off, →mouse or →stick, per-axis sensitivity, activation
    (button/always), flick stick; "Advanced": deadzone, smoothing,
    inversions, virtual gyro.
  - **D-pad:** mode (hat / 4 buttons / 8 directions / radial groundwork).
- **Summary chips** below the artwork: "Combos: N", "Gyro: on",
  "Sticks: modified" — quick access to lists without wandering through tabs.
- **Combo library** — a slide-out panel (drawer): list of the profile's
  combos, step editor (press/release/pause/rumble/break, loops) — the current
  phase 6 editor moves here; combo creation from the button inspector.
- **Key capture** (already implemented in 6.7) is kept as the primary way to
  assign keys.
- **Draft → Apply:** changes accumulate in a draft (the current draft.rs
  model), an "Apply" button in the header + an unsaved-changes indicator;
  Ctrl+S — apply, Ctrl+Z — undo the last draft change.

### 5.3 Profiles

- **Library:** cards/list with search and tags (game, genre, device).
  On a card: name, summary (N remaps, combos, gyro), slot,
  "Apply / Duplicate / Export / Delete" buttons (delete with confirmation).
- **Presets (templates)** — a separate shelf when creating a profile:
  - "Shooter + gyro aim" (gyro→mouse, flick stick, hair-trigger),
  - "Racing" (analog triggers, stick curves),
  - "Desktop" (sticks→mouse, buttons→keys),
  - "Fighting" (combos, turbo),
  - "Platformer" (simple remap, stick zones),
  - "Empty" (passthrough).
  A preset = a TOML template in `profiles/templates/`; a copy is created for
  editing.
- **Slots 1–4:** a visual slot strip, switching hotkeys (already exist),
  drag-n-drop of a profile into a slot.
- **Per-app bindings** (6b): a list of applications → profile; a placeholder
  section until implemented.
- **Import/export** (already exists) + validation with clear errors.

### 5.4 Device (hardware, capability-gated)

Subsections (appear only if the device supports them):

1. **Info:** model, fw, battery, MAC, connection, dongle version;
   "Check for updates" (groundwork) and "Diagnostics" buttons.
2. **Lighting** — see §6, a first-class screen.
3. **Hardware stick curves** (Space Station parity): graphical editor,
   writing with the safety model.
4. **Rumble:** test of both motors + trigger motors (sliders, "Play" button),
   FF-passthrough strength setting.
5. **Backups:** list of taken config backups, "Take backup", "Restore"
   (with confirmation and progress).
6. **Diagnostics:** live tester for all buttons/axes/gyro (the current
   overview tester), latency metrics, operation log, log export.

For generic pads without LED/config the screen shows only Info + Rumble +
Diagnostics — no empty sections.

### 5.5 Settings

- **Application:** theme (dark/light/system), accent, UI scale, language
  (ru/en), GUI autostart, close behavior (minimize to tray — 6b).
- **Daemon:** autostart (systemd user service), status, restart, socket path.
- **Hotkeys:** slot switching, window invocation, emergency passthrough.
- **Log:** log level, log viewing, export.
- **About:** version, license, links (README, protocol, issues).

## 6. Lighting management (in detail)

A separate "Device → Lighting" subsection, not mixed with curves/backups.

```
┌──────────────────────────────────────────────────────────────┐
│  Mode:   [Off] [Steady] [Breathing] [Rainbow] [Streamlined]  │
│                                                              │
│  Color:  ● ● ● ● ● ● ● ●   [HEX #FF7A1A]  [eyedropper]       │
│  Brightness: ▬▬▬▬▬▬▬▬▬▬ 80%                                  │
│  Speed: ▬▬▬▬▬▬▬▬▬▬ (for dynamic modes)                       │
│                                                              │
│  PREVIEW: vector pad with LED zones glowing in the real color│
│                                                              │
│  [Apply to device]   backup: taken 12:40 ✓                   │
│  ████████████░░░░ 43%  writing… → read-back → confirmed ✓    │
└──────────────────────────────────────────────────────────────┘
```

- **Modes — cards with mini previews** (breathing/rainbow animation right on
  the card), the set depends on device capabilities (V4P: off/steady/
  breathing/rainbow/streamlined — per the actual protocol).
- **Color:** quick color palette + HEX field + picker; for multi-zone devices
  (DS4 lightbar, DualSense) — zone selection by clicking the artwork.
- **Preview on the pad artwork:** LED zones glow in the selected color/mode
  even before writing — the user sees what they'll get.
- **Writing:** "Apply to device" button → chunked write with progress
  (DeviceOpRunner no longer freezes input), automatic backup before writing,
  read-back confirmation, toast "Lighting applied ✓", on error — a clear
  message + a "Roll back" button.
- **LED in the profile (optional):** a profile can carry a desired LED mode;
  when applying the profile — offer to apply the lighting (not automatically,
  to avoid surprises).

## 7. Visual design

### 7.1 Theme

- **Dark (default):** graphite `#14161A` background, panels `#1C1F26`,
  borders `#2A2E37`, text `#E6E8EC` / secondary `#9AA0AB`.
- **Accent:** one primary. Options to choose from: **amber `#FF7A1A`**
  (echoes the Flydigi brand) or **cyan `#22D3EE`** (closer to reWASD /
  gaming aesthetics). Semantics: success `#3FB950`, error `#F85149`,
  warning `#D29922`.
- **Light theme** — the same palette inverted, not a separate design.
- Typography: system sans (Inter/Cantarell), values and codes — monospace.
- 8 pt grid, 12 px card radii, no heavy shadows — borders and light fills
  for hierarchy.

### 7.2 Vector pad artwork

A unified style for all models: flat vector with light gradients,
top view + back view (where rear buttons exist), recognizable silhouettes.

| Artwork | Features |
|---|---|
| **Vader 4 Pro** | 19 buttons + hat; **C/Z in their real positions** (verify against photos/test run); M1–M4 on the back view; LED zones for lighting preview |
| **Xbox Series** | standard layout, no gyro/LED |
| **DualShock 4** | touchpad, lightbar (LED zone), gyro |
| **DualSense** | touchpad, lightbar around the touchpad, adaptive triggers |
| **Switch Pro** | A/B/X/Y glyphs in the Nintendo layout (B/A bottom-right), gyro |
| **Generic** | neutral silhouette for unknown pads |

Format: **SVG assets** in `crates/flystation-ui/assets/pads/`, each element
(button/stick/trigger/LED zone) is a separate group with an id, so that:
- render the static parts via `iced::widget::svg` (feature `svg`, resvg);
- draw live highlighting and assignment badges on a canvas layer on top
  (element coordinates come from shared JSON/SVG metadata, not hardcoded as
  now);
- scale without quality loss at any DPI.

Alternative (if the svg widget turns out inconvenient): parse SVG path data
into `canvas::Path` — a single source of truth, everything drawn on canvas.
The decision is made at the 6c.1 prototype stage.

Iconography: our own set of SVG line icons (sections, actions,
PlayStation/Xbox/Nintendo button glyphs, keycaps).

### 7.3 Animations

Restrained: press highlighting (instant), inspector transitions (120 ms),
write progress, LED mode previews. No animations in the input hot path.

## 8. UX patterns

- **First-run onboarding:** pad detected → "Your Vader 4 Pro" card →
  preset selection → done. No dropping into an empty mapping screen.
- **Empty states** with an action ("No combos — create your first").
- **Toasts** for operation results (applied/error/backup), click → log.
- **Confirmations** only for irreversible actions: profile deletion, config
  restore, writing to the device with a foreign backup.
- **Search** in target lists (keys/buttons), profiles, combos.
- **Keyboard:** Tab navigation, Enter — apply in the inspector, Ctrl+S/Z,
  Esc — close drawer/panel.
- **Accessibility:** AA contrast, UI scale 100/125/150 %, all colors
  duplicated with shape/text (not color alone).

## 9. Implementation (mapping to code)

### Reused
- `draft.rs` (profile draft), `keymap.rs` (key capture), `ipc_client.rs`
  (async), `curve_view.rs`, `stick_view.rs`, the combo editor, LED logic in
  `device.rs`, the input tester.

### Changed
- `app.rs`: navigation 8→5 sections, the frame (sidebar + header + status
  bar), inspector state (the selected pad element).
- `pages/`: `layout/analog/motion/combos` merge into `mapping/` (inspector +
  combo drawer); `device` splits into lighting/hardware/diagnostics;
  `overview` is reworked; `profiles` gains presets.
- `widgets/pad_diagram.rs` → a vector artwork system (SVG assets +
  element metadata + a canvas layer for live state).

### New
- `assets/pads/*.svg` + per-model element coordinate metadata.
- `Capabilities` in `flystation-ipc::DeviceInfo` (buttons, sensors, LED
  zones, config support) — the UI is built from them.
- An artwork registry keyed by device model; generic fallback.
- Presets `profiles/templates/*.toml`.
- (Core, in parallel) virtual DS4/Switch/DualSense via uhid; generic drivers
  for the standard protocols — phase 8a.

### Sub-stages of 6c
1. **6c.1 Graphics prototype:** V4P SVG (correct C/Z), rendering in iced,
   live highlighting, click selection. Decision: svg-widget vs canvas-paths.
2. **6c.2 Frame:** sidebar with 5 sections, profile/slot header, status bar,
   theme/palette.
3. **6c.3 Mapping:** button/stick/trigger/gyro inspector, layer strip,
   combo drawer, assignment badges.
4. **6c.4 Device:** LED editor with preview and progress, hardware/backups/
   diagnostics.
5. **6c.5 Profiles:** library, presets, slots; the Overview dashboard;
   onboarding.
6. **6c.6 Polish:** animations, hotkeys, scaling, light theme, artwork for
   the remaining pads (groundwork for 8a), a live run on hardware.

Each sub-stage — update-logic tests + an entry in FIXES.txt, as in phase 6.

## 10. Roadmap (proposal)

```
6c UI 2.0 (this concept)          ← next step
   ├─ in parallel: virtual standards (uhid DS4/Switch/DualSense)
7  Packaging, v0.1 Linux release  ← with the new UI
8a Generic pads (XInput/DS4/DualSense/Switch Pro + SVG)
8  Other Flydigi (V1/V2)
6b Per-app profiles + tray
4b Radial menu
9  Windows port
```

## 11. Decisions (approved by the user on 2026-12-04)

1. **Accent:** neutral and pleasant, unlike the competitors — **sage
   `#8FBC9F`** chosen (dark theme) / `#4E8A69` (light).
2. **Landing:** **Mapping** right away.
3. **Applying:** an explicit **"Apply"** button (draft).
4. **Artwork style:** **flat vector**.
5. **C/Z on the V4P:** confirmed by the user — **below and to the right of
   A/B, to the right of the right stick** (by the right grip). Drawn in 6c.1.
6. **Name:** stays **FlyStation**.

Implementation status as of 2026-12-04: 6c.1–6c.3 complete + partially
6c.4/6c.5 (see FIXES.txt dated 2026-12-04, "UI 2.0"); there were 157 tests at
that point. Current status and test count — in README.md and FIXES.txt.
Remaining for 6c: LED preview on the pad artwork, presets in the profile
library, onboarding, polish, artwork for other pads (groundwork for 8a).
