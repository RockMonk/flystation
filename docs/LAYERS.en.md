# Layers (Shift layers): a guide

Language: English | [Русский](LAYERS.md)

Layers are several alternative button layouts inside one profile. Think of
a keyboard with an Fn key: while you hold Fn, the letter keys act as F1–F12;
release it — letters again. On the gamepad, any button assigned the **Shift**
action plays the Fn role, and a layer is the "second layout".

Typical uses:

- hold M1 — the right stick becomes a mouse, A/B/X/Y become keys 1–4
  (a weapon menu);
- hold LB — a different button layout with other actions;
- a stick zone ("deflected to the edge") activates a layer with other actions.

The profile TOML field reference is [PROFILES.en.md](PROFILES.en.md); this
guide explains how layers behave and how to use them in the UI.

## The five key points

1. **The first layer in the profile is the base layer.** It is active
   whenever no Shift is held. The name does not matter (usually `base`):
   the base is the first `[[layers]]` block, not a layer named "base".
2. **Shift works by holding only.** The layer is active while the Shift
   button is held; release it — back to the previous layer. There is NO
   toggle mode ("press to enable, press to disable") and no permanent jump.
3. **A layer inherits nothing.** A button not mapped in the active layer
   works as the plain physical button (passthrough). A layer overrides only
   what is explicitly mapped in it. An empty layer = all buttons behave as
   if there were no profile.
4. **At most one Shift layer is active** (plus the base). With several
   Shift buttons, the active layer is determined by the transition chain
   starting from the base (see below).
5. **The Shift button itself never reaches the game.** The daemon
   suppresses it so it cannot cause double input (e.g. M1 does not leak
   to the game as M1).

## Quick start in the UI

All layer management lives in the **Profiles** tab (the "Layer" strip above
the layout). Other tabs have no strip.

1. Open the **Profiles** tab and pick a profile (draft).
2. In the "Layer" strip, type a new layer name (e.g. `aim`) and press
   **Create layer**. The new layer is a **copy of the currently selected
   layer** with all its bindings; the UI switches to it immediately.
3. Configure the new layer's layout: click a button on the pad diagram →
   the inspector on the right → pick an action. Untouched buttons are
   inherited from the copy — remove the bindings you do not need
   ("Delete binding") so those buttons act as plain physical buttons.
4. Return to the base layer (click its chip in the strip). Select the
   button that will hold the layer (e.g. M1) → inspector → action kind
   **Shift** → target: `aim`.
5. Apply the profile. Now: M1 held → the `aim` layer is active (shown in
   the status bar, "Layer" line); M1 released → the base layer.

Good to know:

- **Layers cannot be renamed.** Workaround: create a copy with the new
  name, re-point the Shift references to it, delete the old layer.
- **The base layer cannot be deleted** (the first one in the list).
- **A layer with Shift references cannot be deleted** — the UI lists the
  buttons/zones referencing it; remove the references first (change the
  Shift target or delete the binding), then delete.
- **At most 10 layers** per profile; at the limit, creation is refused
  with a hint.
- The colored dots on the layer chips match the layer colors on the pad
  diagram.

## How the active layer is chosen (the chain)

Every frame the daemon builds a chain starting from the base layer:

1. Start at the base layer.
2. In the current layer, find the **alphabetically first** button with a
   Shift action that is currently held. If found — move to its target layer.
3. Repeat: the target layer may have its own Shift buttons (**nested
   layers**). Example: base —M1→ aim —M2→ sniper.
4. Cycle guard: a layer already in the chain is not added again
   (A→B→A stops at B).

Releasing a button breaks the chain where it was: release M2 — back to aim;
release M1 — back to base. If several Shift buttons of one layer are held,
the alphabetically first wins (M1 before M2).

## Shift from a stick/trigger zone

An analog input zone (sticks/triggers, "Analog" tab) can contain a
`shift:<layer>` mapping — the layer is active **while the input is in the
zone** (e.g. the stick deflected past 90%). Details:

- Zone Shift **overrides the button chain**: while the input is in the
  zone, the zone's layer is active even if a Shift button holds another one.
- If several zones of different inputs produce Shift, the last one in the
  order LS → RS → LT → RT wins.
- Targeting the base layer (`shift:<base layer name>`) forces the base
  layer while the input is in the zone (even over a held Shift button).
- Zone boundaries have 2% hysteresis — the layer does not flicker at the
  boundary.
- The layer name in a zone must exist in the profile (checked by validation).

## What happens on a layer change

A layer change is not just "another table": the daemon switches held
buttons cleanly:

- All keys/mouse buttons held by the old layer's remap are **released**;
  buttons mapped in the new layer and physically held are **pressed again**
  in their new role. Nothing gets stuck.
- **Reset**: Toggle latches, Turbo state, an open radial menu, activator
  pulses. Practical consequence: Toggle/Turbo assigned in a Shift layer do
  not survive leaving the layer — keep "persistent" latches in the base
  layer.
- Shift source buttons are suppressed in the virtual pad (never sent to
  the game).

## TOML example

```toml
name = "layers-demo"
device = "vader4pro"

# The first block is the base layer (the name can be anything).
[[layers]]
name = "base"

[layers.map.M1]
type = "shift"
layer = "aim"          # M1 holds the aim layer

[layers.map.A]
type = "button"
code = "A"

# The second block is a Shift layer.
[[layers]]
name = "aim"

[layers.map.A]
type = "key"
code = "KEY_1"         # while M1 is held, A = key 1

[layers.map.B]
type = "key"
code = "KEY_2"

[layers.map.M2]
type = "shift"
layer = "sniper"       # nested: from aim, M2 holds sniper

# The third block is a nested layer (M1+M2 held).
[[layers]]
name = "sniper"

[layers.map.A]
type = "key"
code = "KEY_F"
```

The nested Shift source (M2) is mapped in the `aim` layer — the one we
transition from. Release M2 — back to aim; release M1 — back to base.
Zone Shift:

```toml
[[analog.left_stick.zones]]
name = "full-tilt"
min = 0.9
max = 1.0
mappings = ["shift:aim"]   # stick at full tilt — the aim layer
```

Full examples: `profiles/fps.toml`, `profiles/advanced.toml`.

## FAQ

**I mapped a button in a Shift layer but it does not work.**
Check that the layer is actually active (status bar "Layer") and that the
Shift button is held. Shift works by holding only.

**A button in a Shift layer works "as usual" although I never mapped it.**
By design: unmapped buttons pass through the layer unchanged (passthrough).
There is no layout inheritance from the base layer — but creating a layer
via the UI copies the current layer, so "as usual" may be a copied binding.
Delete the binding to restore passthrough.

**The Shift button "disappeared" from the game.**
Expected: the daemon suppresses Shift sources to avoid double input.

**Toggle/Turbo reset after leaving a layer.**
Yes, any layer change resets latches and Turbo. Keep "persistent" latches
in the base layer.

**A layer cannot be deleted.**
The base (first) layer cannot be deleted. If the layer is in use, the UI
lists the buttons/zones with Shift references to it; remove the references
and retry.

**I created the 11th layer — it fails.**
The limit is 10 layers per profile. Delete an unused one.

**I want to switch layers with a single press ("press to enable").**
Layers are hold-only. Alternatives: a Toggle action on a button (a key/button
latch) or several profiles in slots switched by hotkeys
(`[[slot_hotkeys]]`, `[[shortcuts]]` — see PROFILES.en.md).

## See also

- [PROFILES.en.md](PROFILES.en.md) — the profile field reference (layers,
  activators, zones, combos, slots).
- [ARCHITECTURE.en.md](ARCHITECTURE.en.md) — how the daemon processes input.
- [TROUBLESHOOTING.en.md](TROUBLESHOOTING.en.md) — problem diagnosis.