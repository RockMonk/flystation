> English translation of [RUMBLE_PATTERNS_PLAN.md](./RUMBLE_PATTERNS_PLAN.md).

# Implementation plan: rumble patterns on buttons (Rumble Patterns)

Date: 2026-12-15. Status: **plan awaiting owner approval**, implementation
after the "ok".
Basis: the owner's request — recordable rumble patterns on any buttons
(example: right trigger → LMB + rumble on press, recoil simulation; looping
for automatic fire), a step builder "like in macros", for all gamepads and
modes with rumble access.

## 0. Owner decisions (recorded)

1. **Assignment:** rumble ON TOP of any button mapping (an optional pattern
   in the button inspector), not a separate action. Trigger→LMB stays; rumble
   is added separately.
2. **Modes:** both selectable — `while_held` (loops while held, stops on
   release) and `toggle` (press — start, press again — stop).
3. **Strength:** one "strength" slider by default (both motors equal) +
   an advanced per-motor mode (left/right + trigger motors where present).
4. **Recording:** a manual step builder (strength+duration → add → pause →
   another step → a "loop" toggle). No live capture from games.
5. **Storage:** a **global pattern library shared across profiles** (confirmed
   by the owner on 2026-12-15). Patterns live in the global library (daemon,
   persistence); profiles reference them by name. For portability a profile
   can embed definitions (`[[rumble_patterns]]`) — embedded ones override
   library ones by name.
6. **UI section name:** "Rumble patterns".
7. **Loop preview:** plays until "Stop" is pressed (no auto-stop).

## 1. What already exists (not building from scratch)

The engine (`input-engine`) already supports almost all the mechanics:
- `ComboStep::Rumble { left, right, left_trigger, right_trigger, duration_ms }`
  and `ComboStep::Pause { ms }` (`combos.rs:36–79`).
- `Combo.repeat`: `0` = infinite loop, `1` = once, up to 1000 (`combos.rs:128`).
- `ComboPlayer` plays steps on a virtual clock; Rumble/Pause have durations
  that pause the following steps (`combos.rs:226–313`).
- The engine emits `EngineOutput.rumble_events` from combos (`engine.rs:1421–1435`).
- The daemon routes `rumble_events` → `mixer.set_combo(until=now+duration)`
  in ALL sessions: V1 (`main.rs:605`), Switch (`:1084`), evdev/Sony/XInput (`:1356`).
- Refreshing active rumble: V1 — added 2026-12-15 (`rumble_refresh_due`,
  50 ms), Switch — already existed (`RUMBLE_REFRESH`), evdev FF_RUMBLE — an
  infinite effect until STOP (`linux.rs:767–784`), duration via the mixer
  deadline.
- Assigning a combo to a button: `Action::Combo` + inspector (`layout.rs:1011,1102`).
- UI rumble test: 4 motor sliders + duration (`rumble.rs:64–83,121–204`),
  IPC `Request::Rumble { left, right, left_trigger, right_trigger, duration_ms }`.

**What's missing (we build):**
- A. Stopping a looped pattern on button release (currently `Action::Combo`
  starts on the press edge and doesn't stop on release — `engine.rs:598`).
- B. A separate "rumble pattern" entity + a binding ON TOP of a button mapping
  (currently "one button = one action", `Layer.map: BTreeMap<String, Action>`).
- C. A UI pattern builder with a step STRENGTH editor (in the combo editor
  strength isn't editable — only duration; `combos.rs:120–126,189–195`).
- D. Pattern preview (play from the UI before applying).

## 2. Data model (input-engine)

A new module `input-engine/src/rumble.rs` (or a section in `combos.rs`):

```rust
/// A rumble pattern step. Rumble and pause only (no buttons/keys).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RumbleStep {
    Rumble {
        left: u8, right: u8,
        #[serde(default)] left_trigger: u8,
        #[serde(default)] right_trigger: u8,
        duration_ms: u64,
    },
    Pause { ms: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RumblePattern {
    pub name: String,
    pub steps: Vec<RumbleStep>,
    /// Loop (infinitely, while the source is active).
    #[serde(default)]
    pub looped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RumbleMode { WhileHeld, Toggle }

/// Pattern binding on top of a button mapping (in the layer, like activators).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RumbleBinding {
    pub pattern: String,
    #[serde(default)]
    pub mode: RumbleMode,   // default = WhileHeld
}
```

Changes to `profile.rs`:
- `Profile.rumble_patterns: Vec<RumblePattern>` (`#[serde(default)]`).
- `Layer.rumble: BTreeMap<String, RumbleBinding>` (`#[serde(default)]`) — a
  "button → binding" map parallel to `map` and `activators` (doesn't break TOML).
- `validate()`: the pattern name exists; steps are non-empty; `duration_ms ≤ 10_000`,
  `Pause.ms ≤ 60_000`, strength 0..=255; `looped` requires ≥ 1 Rumble step;
  `Layer.rumble` references point to existing patterns; renaming/deleting a
  pattern updates/forbids references (like combos).
- Limits: `MAX_RUMBLE_PATTERN_STEPS` (e.g. 64), `MAX_RUMBLE_PATTERNS` (e.g. 64).

**"One + per-motor" strength: the model stores per-motor fields (like ComboStep::Rumble).**
The UI "strength" slider writes `left = right = strength`, `left_trigger = right_trigger = 0`;
the advanced mode edits all four. No separate `strength` field is needed.

### TOML example (backward compatible — new fields are optional)

```toml
[[rumble_patterns]]
name = "recoil"
looped = true
[[rumble_patterns.steps]]
type = "rumble"
left = 220
right = 220
duration_ms = 60
[[rumble_patterns.steps]]
type = "pause"
ms = 40

# In the layer: trigger → LMB (regular mapping) + rumble on top
[layers.map]
RT = { type = "mouse_button", button = "BTN_LEFT" }
[layers.rumble]
RT = { pattern = "recoil", mode = "while_held" }
```

## 3. Engine (input-engine/engine.rs)

Execution — **reuse `ComboPlayer`**: the pattern is lowered to
`Combo { name, steps: RumbleStep→ComboStep, repeat: looped ? 0 : 1 }`.

A new isolated binding subsystem (doesn't touch `Action::Combo`):
- State: `rumble_players: BTreeMap<String, RumblePlayerState>` keyed by the
  canonical source button name; `RumblePlayerState { player: ComboPlayer, mode: RumbleMode }`.
- In the button processing loop (next to `execute_action`, `engine.rs:1262`),
  using the same `eff_pressed`/`eff_was` (accounting for activators):
  - **Press edge:** `WhileHeld` → create/start the pattern player;
    `Toggle` → if running — stop, otherwise start.
  - **Release edge:** `WhileHeld` → stop the player and emit a zero
    `RumbleEvent` (immediately clear the mixer's combo slot).
  - A non-looped pattern (`looped=false`) plays once on press.
- Every frame: `update()` of active players → `ComboEvent::Rumble` → `rumble_events`
  (the same conversion as for combos, `engine.rs:1421–1435`).
- Aggregation: if several sources are active — max-combine into a single
  `RumbleEvent` per frame (best-effort; usually one pattern is active).
  Constraint: the mixer has a single combo slot — `Action::Combo` and a
  rumble binding share the channel; on simultaneity, priority/max. Document this.
- `release_held()` / profile switch / layer switch: stop all rumble players,
  emit a zero event (like combos, `engine.rs:697–704`).
- The binding follows the active layer (Shift): on a layer switch active
  players are stopped (the source is no longer in the active layer).

**Why separate from `Action::Combo`:** the binding is an overlay on top of ANY
action (including `mouse_button`), not an action in itself. The isolated
subsystem doesn't change the behavior of existing combos/profiles (the V4P
is unaffected).

## 4. Daemon + IPC

- The `rumble_events` → `mixer.set_combo` flow already exists in all sessions —
  no new routes needed. The V1 refresh (fix of 2026-12-15) covers patterns.
- Immediate stop on release: a zero `RumbleEvent` → `set_combo(STOP, now)`.
- **Preview (new):** `Request::TestRumblePattern { steps: Vec<RumbleStep>, looped: bool }`
  (`flystation-ipc`): the daemon puts a temporary player into `SharedState`
  (modeled on `pending_rumble`), the session plays it into `rumble_events` →
  mixer. `Request::StopRumblePreview` kills the preview. **The loop plays until
  "Stop"** (owner decision; no auto-stop). On profile switch/device disconnect
  the preview is force-killed (protection against sticking).
- **Global library (new):** the daemon owns the pattern library, persistence
  `~/.config/flystation/rumble-patterns.toml`. IPC CRUD:
  `ListRumblePatterns`, `SaveRumblePattern { pattern }`, `DeleteRumblePattern { name }`.
  On `ApplyProfile` the daemon resolves `Layer.rumble` references against the
  library and injects definitions into `Profile.rumble_patterns` (ones embedded
  in TOML override library ones by name). Profile export embeds the used
  patterns (portability); import may save them into the library.
- `Request::Rumble` (single-step test) stays as is.

## 5. UI (flystation-ui)

### 5a. "Rumble patterns" panel (new `MappingPanel::RumblePatterns`)
New file `pages/rumble_patterns.rs` + `app/update_rumble_patterns.rs`
(modeled on `pages/combos.rs` / `update_combos.rs`):
- Pattern list: Select chips / "Add" / "Delete" (deletion forbidden when
  referenced in `layers.rumble`), name (rename updates references).
- Step builder for the selected pattern:
  - Rumble step row: "strength" slider 0..=255 (writes left=right) + duration
    (slider + number field, reuse `number_edit`); an "advanced" button → 4
    motor sliders (reuse `motor_row` from `rumble.rs:64–83`), LT/RT visible
    only with `has_trigger_rumble` (V4P) / xinput / switch.
  - Pause step row: ms (slider + number).
  - "Add rumble" / "Add pause", "Up"/"Down"/"Delete" per step.
  - "Loop" toggle (`looped`).
  - Live `validate()` status (like combos).
  - "Preview" (Test → `TestRumblePattern`) / "Stop".
- Messages: `RumblePatternsMessage` (Select/Add/Delete/NameChanged/AddStep/
  DeleteStep/MoveStep/StrengthChanged/DurationChanged/PauseChanged/LoopChanged/
  AdvancedToggle/LeftChanged/RightChanged/LeftTriggerChanged/RightTriggerChanged/
  Test/Stop/NumberEdit…). Mutations via `draft.edit` / `edit_transient` /
  `commit_transient` (undo/redo like combos).
- Navigation: `NavSection`/palette (`helpers.rs`), wiring in `view_mapping.rs`.
- Capability gate: panel/controls only if the device has rumble.

### 5b. Button inspector — rumble overlay (`pages/layout.rs` + `update_layout.rs`)
- In the button inspector (after action/activators, `layout.rs:969–1185`) a
  "Rumble on press" block:
  - pick_list of patterns (`profile.rumble_patterns`) + a "none" option;
  - mode chips `while_held` / `toggle`;
  - writes `layer.rumble[button] = RumbleBinding { pattern, mode }` / removes it.
- New `LayoutMessage`s: `SetRumblePattern(Option<String>)`, `SetRumbleMode(RumbleMode)`.
- A badge on the button in the layout (e.g. `Rv:recoil`) + a dangling-reference
  warning (modeled on combos `layout.rs:424,473`).
- Gate: the block only when the device has rumble and patterns are non-empty
  (a "create a pattern" hint, like combos `update_layout.rs:56–65`).

### 5c. Rumble test page (`rumble.rs`)
- Unchanged (the single-step test stays). Motor sliders are reused in the
  builder (5a).

## 6. Cross-device support (all modes with rumble)

| Device/mode | Rumble transport | Refresh | Trigger motors |
|---|---|---|---|
| Flydigi V1 (V4P) | hidraw `0x0F` | 50 ms (exists) | yes |
| Flydigi V1 (V2/2P, Apex4, Vader3Pro) | hidraw `0x0F` | 50 ms (fix 2026-12-15) | no (LT/RT=0) |
| Switch Pro (BT/USB) | hidraw HD-rumble | 50 ms (exists) | no (LT→left, RT→right) |
| Sony DS4/DualSense/Edge | evdev FF_RUMBLE | not needed (effect until STOP) | no |
| XInput (V4P XInput, 8BitDo/GameSir) | evdev FF_RUMBLE | not needed | no |
| Native (any) | the session's physical transport | per session | per model |

- The daemon already zeroes LT/RT for models without trigger motors (`main.rs:718–725`).
- Patterns work wherever the session sends `rumble_events` (all current ones).
- Live verification is on the owner: V2 Pro (recoil on the trigger, loop while
  held, toggle, strength/duration); V4P per-motor if available; Sony/XInput if
  available.

## 7. Tests (each stage)

- **input-engine:** serde roundtrip of `RumblePattern`/`RumbleBinding`; validate
  (limits, references, looped≥1 rumble); lowering to Combo; engine: WhileHeld
  start/stop-on-release (+zero event), Toggle start/stop, looped repeats
  rumble_events, non-looped once, overlay independent of Action (RT→mouse+rumble),
  layer/profile switch kills players, aggregation of multiple sources.
- **UI:** builder update tests (add/edit/remove step, strength, duration,
  pause, loop, advanced per-motor), inspector binding (set/clear/mode),
  deletion forbidden when referenced, rename updates references, capability gate.
- **IPC:** roundtrip of `TestRumblePattern`/stop (mock).
- **Integration:** mock device — pattern → rumble_events → mixer → write.
- **Hardware (owner checklist):** recoil on the V2 Pro trigger; loop while held /
  stop on release; toggle; strength and duration adjustment; pauses between
  pulses; a looped "automatic". clippy `-D warnings`, fmt, `cargo test`.

## 8. Implementation stages (each — tests + clippy + fmt + FIXES + commit)

- **Stage 1 — model + engine.** `rumble.rs` (RumbleStep/Pattern/Binding/Mode),
  profile fields (`rumble_patterns`, `Layer.rumble`) + validate, the binding
  subsystem in the engine (while_held/toggle, stop-on-release, lowering to
  ComboPlayer), tests. Verification via a TOML profile + CLI (no UI). Profile
  backward compatibility.
- **Stage 2 — global library.** Daemon persistence (`rumble-patterns.toml`),
  IPC CRUD (List/Save/Delete), reference resolution on ApplyProfile + injection
  into the profile, tests (mock-IPC, roundtrip, resolution).
- **Stage 3 — UI builder.** "Rumble patterns" panel (managing the global
  library via IPC), messages, strength editor (reuse motor_row), duration/
  pause/loop/advanced, navigation, tests.
- **Stage 4 — inspector overlay.** "Rumble on press" block in layout
  (pick_list of patterns from the library + mode), binding in the draft
  `Layer.rumble`, badge/warning, capability gate, tests.
- **Stage 5 — preview.** IPC `TestRumblePattern`/`StopRumblePreview` + daemon
  player (loop until "Stop") + UI "Preview"/"Stop", tests.
- **Stage 6 — docs + hardware + portability.** PROFILES.md (TOML), README EN/RU,
  PLAN (new phase), DEVICE_SUPPORT_RESEARCH (matrix), ARCHITECTURE, an
  `fps.toml` example (recoil/automatic), export/import with pattern embedding,
  FIXES; live verification by the owner; commit.

Estimate: stage 1 — ~1 day; 2 — ~0.5–1 day; 3 — ~1–2 days; 4 — ~0.5–1 day;
5 — ~0.5 day; 6 — ~0.5 day + live checks. Total ~4–6 days of part-time work.

## 9. Risks / compatibility

- **Backward compatibility:** new fields `#[serde(default)]` — old profiles
  load unchanged; the overlay is opt-in. V4P/existing combo behavior doesn't
  change (the subsystem is isolated).
- **Single mixer combo slot:** `Action::Combo` and the rumble overlay share
  the channel; simultaneity — max/best-effort, document it. Usually one source
  is active.
- **Hot path:** players tick every frame; don't allocate per frame when idle
  (precompute "has bindings", like the Shift flag in audit P2-2).
  rumble_events — a reused Vec.
- **Stop on profile/layer/mute/disconnect change:** kill players + zero event
  so rumble doesn't "stick" (like combos).
- **Don't raise above experimental without hardware** (Sony/XInput per-motor
  trigger rumble is absent — be honest in the UI).

## 10. Resolved questions (2026-12-15)

- UI section name: **"Rumble patterns"** (a separate section of the mapping
  workspace).
- Loop preview: **plays until "Stop"** (force-killed on profile switch/device
  disconnect).
- **Global pattern library shared across profiles — we add it** (stage 2):
  daemon persistence + IPC CRUD + reference resolution on ApplyProfile;
  export embeds patterns for portability.
