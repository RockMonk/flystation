//! Audit 2026-12-13 (P2-2): the engine's hot path does not allocate in
//! steady state. A counter on the global allocator; scenarios run
//! sequentially in a single test (the counter is shared across the binary).

use input_engine::engine::EngineOutput;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The allocation counter is process-global: tests in this binary must
/// not run concurrently or they pollute each other's measurements.
static TEST_LOCK: Mutex<()> = Mutex::new(());

use flydigi_proto::{Buttons, DeviceState};
use input_engine::engine::Engine;
use input_engine::profile::Profile;

struct CountingAlloc;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Allocations over `frames` frames with unchanged input after warm-up.
fn steady_allocs(engine: &mut Engine, input: &DeviceState, frames: u64) -> usize {
    for t in 0..10 {
        engine.process_with_dt(input, t * 16, 16.0);
    }
    ALLOCS.store(0, Ordering::SeqCst);
    for t in 10..frames {
        engine.process_with_dt(input, t * 16, 16.0);
    }
    ALLOCS.load(Ordering::SeqCst)
}

#[test]
fn hot_path_does_not_allocate_in_steady_state() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // 1. Passthrough profile without Shift/zones/combos.
    let mut e = Engine::new(Profile::default_for_connected_kind("flydigi-v1"));
    let input = DeviceState {
        buttons: Buttons::A,
        lx: 12345,
        ry: -2345,
        ..DeviceState::default()
    };
    assert_eq!(steady_allocs(&mut e, &input, 1010), 0, "passthrough");

    // 2. Button Shift held down: the chain comes from the cache, the layer does not change.
    let p = Profile::from_toml(
        r#"
name = "shift"
device = "vader4pro"
[[layers]]
name = "base"
[layers.map]
M1 = { type = "shift", layer = "aim" }
[[layers]]
name = "aim"
[layers.map]
A = { type = "key", code = "KEY_X" }
"#,
    )
    .unwrap();
    let mut e = Engine::new(p);
    let input = DeviceState {
        buttons: Buttons::M1 | Buttons::A,
        ..DeviceState::default()
    };
    assert_eq!(steady_allocs(&mut e, &input, 1010), 0, "shift cache");

    // 3. Gyro enabled: settings without cloning, the remainder accumulates in the processor.
    let p = Profile::from_toml(
        r#"
name = "gyro"
device = "vader4pro"
[[layers]]
name = "base"
[layers.map]
[gyro]
enabled = true
sensitivity_x = 100.0
sensitivity_y = 100.0
"#,
    )
    .unwrap();
    let mut e = Engine::new(p);
    let input = DeviceState {
        gyro: [10.0, -20.0, 5.0],
        ..DeviceState::default()
    };
    assert_eq!(steady_allocs(&mut e, &input, 1010), 0, "gyro");

    // 3b. Gyro→stick with game-channel compensation + dt-based smoothing
    // (variants 1/2, user request 2026-12-20): the curve/filter/deadzone/
    // compensation stages are pure stack math — no steady-state allocation.
    let p = Profile::from_toml(
        r#"
name = "gyro-stick"
device = "vader4pro"
[[layers]]
name = "base"
[layers.map]
[gyro]
enabled = true
target = "stick"
sensitivity_x = 2.0
sensitivity_y = 2.0
smoothing = 0.35
stick_curve = 0.7
stick_filter = 0.3
game_deadzone = 0.15
game_curve = 2.0
"#,
    )
    .unwrap();
    let mut e = Engine::new(p);
    let input = DeviceState {
        gyro: [10.0, -20.0, 5.0],
        ..DeviceState::default()
    };
    assert_eq!(
        steady_allocs(&mut e, &input, 1010),
        0,
        "gyro stick compensation"
    );

    // 4. Stick zone active and held (hysteresis, no jitter).
    let p = Profile::from_toml(
        r#"
name = "zone"
device = "vader4pro"
[[layers]]
name = "base"
[layers.map]
[[analog.left_stick.zones]]
name = "walk"
min = 0.5
max = 0.8
mappings = ["key:KEY_W"]
"#,
    )
    .unwrap();
    let mut e = Engine::new(p);
    let input = DeviceState {
        lx: 20000,
        ..DeviceState::default()
    };
    assert_eq!(steady_allocs(&mut e, &input, 1010), 0, "zone hold");
}

/// Allocations over `repeats` cycles of `cycle` (input states, 16 ms apart)
/// after a 3-cycle warm-up, using one caller-owned `EngineOutput` buffer.
/// Returns (allocs, events_seen_in_first_cycle) so callers can assert the
/// scenario really generates events instead of passing vacuously.
fn cycle_allocs(engine: &mut Engine, cycle: &[DeviceState]) -> (usize, usize) {
    let mut out = EngineOutput::default();
    let mut t: u64 = 0;
    let mut first_events = 0usize;
    for _ in 0..3 {
        for input in cycle {
            engine.process_with_dt_into(input, t * 16, 16.0, &mut out);
            t += 1;
            if t <= cycle.len() as u64 {
                first_events += out.key_events.len() + out.mouse_events.len();
            }
        }
    }
    ALLOCS.store(0, Ordering::SeqCst);
    for _ in 0..250 {
        for input in cycle {
            engine.process_with_dt_into(input, t * 16, 16.0, &mut out);
            t += 1;
        }
    }
    (ALLOCS.load(Ordering::SeqCst), first_events)
}

#[test]
fn hot_path_does_not_allocate_on_event_frames() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // 1. Key press / hold / release: the event Vec grows once during
    //    warm-up and is reused afterwards.
    let p = Profile::from_toml(
        r#"
name = "key"
device = "vader4pro"
[[layers]]
name = "base"
[layers.map]
A = { type = "key", code = "KEY_X" }
"#,
    )
    .unwrap();
    let mut e = Engine::new(p);
    let pressed = DeviceState {
        buttons: Buttons::A,
        ..DeviceState::default()
    };
    let (allocs, events) = cycle_allocs(
        &mut e,
        &[
            pressed,
            pressed,
            DeviceState::default(),
            DeviceState::default(),
        ],
    );
    assert!(events > 0, "key scenario must generate events");
    assert_eq!(allocs, 0, "key press/release");

    // 2. Shift layer switch: press on the shifted layer, then release
    //    the shift button while the key is still held.
    let p = Profile::from_toml(
        r#"
name = "shift"
device = "vader4pro"
[[layers]]
name = "base"
[layers.map]
M1 = { type = "shift", layer = "aim" }
[[layers]]
name = "aim"
[layers.map]
A = { type = "key", code = "KEY_X" }
"#,
    )
    .unwrap();
    let mut e = Engine::new(p);
    let both = DeviceState {
        buttons: Buttons::M1 | Buttons::A,
        ..DeviceState::default()
    };
    let shift_only = DeviceState {
        buttons: Buttons::M1,
        ..DeviceState::default()
    };
    let (allocs, events) = cycle_allocs(&mut e, &[both, both, shift_only, DeviceState::default()]);
    assert!(events > 0, "shift scenario must generate events");
    assert_eq!(allocs, 0, "shift switch");

    // 3. Stick zone enter / hold / exit.
    let p = Profile::from_toml(
        r#"
name = "zone"
device = "vader4pro"
[[layers]]
name = "base"
[layers.map]
[[analog.left_stick.zones]]
name = "walk"
min = 0.5
max = 0.8
mappings = ["key:KEY_W"]
"#,
    )
    .unwrap();
    let mut e = Engine::new(p);
    let in_zone = DeviceState {
        lx: 20000,
        ..DeviceState::default()
    };
    let (allocs, events) = cycle_allocs(
        &mut e,
        &[
            in_zone,
            in_zone,
            DeviceState::default(),
            DeviceState::default(),
        ],
    );
    assert!(events > 0, "zone scenario must generate events");
    assert_eq!(allocs, 0, "zone enter/exit");

    // 4. Chord: two keys + a mouse button pressed and released together.
    let p = Profile::from_toml(
        r#"
name = "chord"
device = "vader4pro"
[[layers]]
name = "base"
[layers.map]
M1 = { type = "chord", targets = ["key:KEY_LEFTCTRL", "key:KEY_C", "mouse:BTN_LEFT"] }
"#,
    )
    .unwrap();
    let mut e = Engine::new(p);
    let held = DeviceState {
        buttons: Buttons::M1,
        ..DeviceState::default()
    };
    let (allocs, events) = cycle_allocs(
        &mut e,
        &[held, held, DeviceState::default(), DeviceState::default()],
    );
    assert!(events > 0, "chord scenario must generate events");
    assert_eq!(allocs, 0, "chord press/release");
}
