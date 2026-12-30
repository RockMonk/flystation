use super::*;

mod analog_edit;
mod app_settings;
mod device_page;
mod draft_retarget;
mod live;
mod mapping;
mod nav;
mod profile_apply;
mod recording;
mod zones;

fn connected_status() -> DaemonStatus {
    DaemonStatus {
        protocol_version: 1,
        daemon_version: "test".into(),
        pid: 1,
        uptime_ms: 0,
        device_connected: true,
        device_path: None,
        device_kind: "flydigi-v1".into(),
        frames_hz: 0,
        polling_rate_hz: 0,
        output_device: "xinput".into(),
        virtual_pad_present: true,
        output_error: None,
        latency_p50_us: 0,
        latency_p95_us: 0,
        latency_max_us: 0,
    }
}

fn recording_state() -> FlyStation {
    let mut state = FlyStation {
        status: Some(connected_status()),
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    let _ = update(&mut state, Message::Combos(CombosMessage::StartRecording));
    // Start in the past — test events pass the time filter.
    if let Some(rec) = &mut state.macro_recording {
        rec.start_wall_ms = 1000;
    }
    state
}

fn backdate_toast_anim(state: &mut FlyStation, elapsed_ms: u64) {
    state.toast_anim.since_ms = macro_recorder::now_wall_ms().saturating_sub(elapsed_ms);
}

fn sample_live() -> LiveState {
    LiveState {
        buttons: vec!["A".into()],
        hat: "center".into(),
        lx: 0,
        ly: 0,
        rx: 0,
        ry: 0,
        lt: 0,
        rt: 0,
        gyro: [0.0; 3],
        accel: [0.0; 3],
        battery: None,
        active_layer: "base".into(),
        timestamp_ms: 1,
        radial_menu: None,
    }
}
