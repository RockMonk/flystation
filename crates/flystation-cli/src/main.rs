//! FlyStation CLI (skeleton). Commands are implemented phase by phase.

use clap::{Parser, Subcommand};
use flystation_ipc::Request;
use platform::OutputBackend;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(name = "flystation", version, about = "FlyStation CLI (каркас)")]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Allow direct hidraw access while the daemon is running
    /// (conflicts with the daemon's session; for debugging only).
    #[arg(long, global = true)]
    force_direct: bool,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show connected Flydigi devices
    Info,
    /// Daemon status via IPC (pid, uptime, device, latency metrics)
    Status,
    /// Gracefully stop the daemon via IPC (Shutdown): the session ends,
    /// HidHide visibility is restored, virtual pads and motors are released
    Stop,
    /// Dump HID reports (sniffer, Phase 0)
    Dump {
        /// Print raw bytes
        #[arg(short, long)]
        raw: bool,
        /// Decode full state (buttons/sticks/triggers/gyro)
        #[arg(short, long)]
        decoded: bool,
        /// Number of reports
        #[arg(short, long, default_value_t = 20)]
        count: usize,
        /// Path to hidraw (default: vendor interface, iface 2)
        #[arg(short, long)]
        path: Option<String>,
    },
    /// Interactive button map check: prints changes on presses (Phase 0)
    Buttons {
        /// Capture window, seconds
        #[arg(short, long, default_value_t = 30)]
        secs: u64,
    },
    /// Capture gyro with integration to measure scale (Phase 0)
    Gyro {
        /// Capture window, seconds
        #[arg(short, long, default_value_t = 12)]
        secs: u64,
        /// Known rotation angle, degrees
        #[arg(short, long, default_value_t = 360.0)]
        angle: f64,
    },
    /// Passthrough: physical pad → virtual (uinput), Phase 2
    Passthrough {
        /// Duration, seconds
        #[arg(short, long, default_value_t = 60)]
        secs: u64,
    },
    /// Rumble test via the virtual pad (FF path), Linux
    Fftest,
    /// Apply a profile
    Apply { profile: PathBuf },
    /// List profiles known to the daemon
    Profiles,
    /// Name of the daemon's active profile
    CurrentProfile,
    /// Rumble test
    Rumble {
        #[arg(default_value_t = 128)]
        left: u8,
        #[arg(default_value_t = 128)]
        right: u8,
        /// Duration, seconds
        #[arg(short, long, default_value_t = 2)]
        secs: u64,
        /// Left trigger strength (defaults to left)
        #[arg(long)]
        left_trigger: Option<u8>,
        /// Right trigger strength (defaults to right)
        #[arg(long)]
        right_trigger: Option<u8>,
    },
    /// Device lighting control (V1 LED config)
    Led {
        #[command(subcommand)]
        action: LedCommand,
    },
    /// Device stick and trigger curves (V1 main config)
    StickCurve {
        #[command(subcommand)]
        action: StickCurveCommand,
    },
    /// Show logs
    Logs,
    /// Gyro/mouse settings of the active profile
    Settings {
        #[command(subcommand)]
        action: SettingsCommand,
    },
    /// Device configuration (Phase 5, V1 config blobs)
    DeviceConfig {
        #[command(subcommand)]
        action: DeviceConfigCommand,
    },
}

#[derive(Debug, Subcommand)]
// The `Set` variant carries every optional gyro/stick/mouse flag inline (clap
// derive requires the fields in the variant); it is built once at parse time,
// so the size gap over the unit `Show` variant is harmless.
#[allow(clippy::large_enum_variant)]
enum SettingsCommand {
    /// Show current gyro, stick→mouse and mouse→stick settings
    Show,
    /// Change settings (unspecified parameters stay as they are)
    Set {
        /// Gyro: enable or disable (true/false)
        #[arg(long)]
        gyro_enabled: Option<bool>,
        /// Gyro: X sensitivity, counts/°
        #[arg(long)]
        gyro_sensitivity_x: Option<f32>,
        /// Gyro: Y sensitivity, counts/°
        #[arg(long)]
        gyro_sensitivity_y: Option<f32>,
        /// Gyro: deadzone, °/s
        #[arg(long)]
        gyro_deadzone_dps: Option<f32>,
        /// Gyro: smoothing 0.0..=0.95
        #[arg(long)]
        gyro_smoothing: Option<f32>,
        /// Gyro: invert X (true/false)
        #[arg(long)]
        gyro_invert_x: Option<bool>,
        /// Gyro: invert Y (true/false)
        #[arg(long)]
        gyro_invert_y: Option<bool>,
        /// Gyro: invert Z, roll (true/false)
        #[arg(long)]
        gyro_invert_z: Option<bool>,
        /// Gyro→stick: target stick (left/right)
        #[arg(long)]
        gyro_stick_side: Option<String>,
        /// Gyro→stick: merge mode (replace/add)
        #[arg(long)]
        gyro_stick_merge: Option<String>,
        /// Gyro→stick: dt filter jitter↔smooth -1.0..=1.0
        #[arg(long)]
        gyro_stick_filter: Option<f32>,
        /// Gyro→stick: deflection deadzone 0.0..=0.3
        #[arg(long)]
        gyro_stick_deadzone: Option<f32>,
        /// Gyro→stick: response curve exponent 0.3..=3.0
        #[arg(long)]
        gyro_stick_curve: Option<f32>,
        /// Gyro→stick: compensate the game's stick deadzone 0.0..=0.5
        #[arg(long)]
        gyro_game_deadzone: Option<f32>,
        /// Gyro→stick: compensate the game's stick curve exponent 1.0..=3.0
        #[arg(long)]
        gyro_game_curve: Option<f32>,
        /// Left stick→mouse: enable or disable (true/false)
        #[arg(long)]
        stick_mouse_left_enabled: Option<bool>,
        /// Left stick→mouse: X sensitivity, counts/sec
        #[arg(long)]
        stick_mouse_left_sensitivity_x: Option<f32>,
        /// Left stick→mouse: Y sensitivity, counts/sec
        #[arg(long)]
        stick_mouse_left_sensitivity_y: Option<f32>,
        /// Left stick→mouse: deadzone 0.0..=0.9
        #[arg(long)]
        stick_mouse_left_deadzone: Option<f32>,
        /// Left stick→mouse: invert X (true/false)
        #[arg(long)]
        stick_mouse_left_invert_x: Option<bool>,
        /// Left stick→mouse: invert Y (true/false)
        #[arg(long)]
        stick_mouse_left_invert_y: Option<bool>,
        /// Right stick→mouse: enable or disable (true/false)
        #[arg(long)]
        stick_mouse_right_enabled: Option<bool>,
        /// Right stick→mouse: X sensitivity, counts/sec
        #[arg(long)]
        stick_mouse_right_sensitivity_x: Option<f32>,
        /// Right stick→mouse: Y sensitivity, counts/sec
        #[arg(long)]
        stick_mouse_right_sensitivity_y: Option<f32>,
        /// Right stick→mouse: deadzone 0.0..=0.9
        #[arg(long)]
        stick_mouse_right_deadzone: Option<f32>,
        /// Right stick→mouse: invert X (true/false)
        #[arg(long)]
        stick_mouse_right_invert_x: Option<bool>,
        /// Right stick→mouse: invert Y (true/false)
        #[arg(long)]
        stick_mouse_right_invert_y: Option<bool>,
        /// Mouse→stick: enable or disable (true/false)
        #[arg(long)]
        mouse_stick_enabled: Option<bool>,
        /// Mouse→stick: sensitivity, deflection fraction per count
        #[arg(long)]
        mouse_stick_sensitivity: Option<f32>,
        /// Mouse→stick: return-to-center time, ms
        #[arg(long)]
        mouse_stick_decay_ms: Option<u64>,
        /// Mouse→stick: invert X (true/false)
        #[arg(long)]
        mouse_stick_invert_x: Option<bool>,
        /// Mouse→stick: invert Y (true/false)
        #[arg(long)]
        mouse_stick_invert_y: Option<bool>,
    },
    /// Reset settings to the verified Vader 4 Pro values
    ResetVader4Pro,
}

#[derive(Debug, Subcommand)]
enum LedCommand {
    /// Show the current LED config (read-only)
    Show {
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
    },
    /// All LEDs one color (steady), write with backup and read-back
    Steady {
        /// Color RRGGBB or #RRGGBB
        color: String,
        /// Brightness 0..=100 (default: current value from the config)
        #[arg(long)]
        brightness: Option<u8>,
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
        /// Where to save a backup of the current LED config before writing
        #[arg(long)]
        backup: Option<PathBuf>,
    },
    /// Streamlined effect, write with backup and read-back
    Streamlined {
        /// Effect speed 0..=100
        #[arg(long, default_value_t = 50)]
        speed: u8,
        /// Brightness 0..=100 (default: current value from the config)
        #[arg(long)]
        brightness: Option<u8>,
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
        /// Where to save a backup of the current LED config before writing
        #[arg(long)]
        backup: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum StickCurveCommand {
    /// Show all stick and trigger curves (read-only)
    Show {
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
    },
    /// Set a curve (unspecified fields stay as they are), write with backup and read-back
    Set {
        /// Curve: left, right, trigger-left or trigger-right
        target: String,
        /// Curve type
        #[arg(long = "type")]
        curve_type: Option<u8>,
        /// Deadzone (zero)
        #[arg(long)]
        zero: Option<u8>,
        /// Point 0, X
        #[arg(long)]
        point0_x: Option<u8>,
        /// Point 0, Y
        #[arg(long)]
        point0_y: Option<u8>,
        /// Point 1, X
        #[arg(long)]
        point1_x: Option<u8>,
        /// Point 1, Y
        #[arg(long)]
        point1_y: Option<u8>,
        /// End point (end)
        #[arg(long)]
        end: Option<u8>,
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
        /// Where to save a backup of the current config before writing
        #[arg(long)]
        backup: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum DeviceConfigCommand {
    /// Read the main config blob and show the parsed result (read-only)
    Show {
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
    },
    /// Read the main config blob and save the raw bytes to a file (backup)
    Dump {
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// File for the raw blob (520 bytes)
        file: PathBuf,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
    },
    /// Take a full backup: main blob to a file, LED blob to a .led.bin file next to it
    Backup {
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// File for the raw blob (520 bytes)
        file: PathBuf,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
    },
    /// Restore a config blob from a file: backup the current one, write, read-back, roll back on mismatch
    Restore {
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// File with the raw blob (520 bytes; with --led, the LED blob)
        file: PathBuf,
        /// Where to save a backup of the current config before writing
        #[arg(long)]
        backup: Option<PathBuf>,
        /// Restore the LED blob instead of the main config
        #[arg(long)]
        led: bool,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
    },
    /// Read the LED config and show the parsed result (read-only)
    LedShow {
        /// Device configuration ID
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Path to the HID device (default: first found)
        #[arg(long)]
        path: Option<String>,
    },
    /// Read the controller auto-sleep timeout (Vader 4 Pro, DInput)
    SleepGet,
    /// Set the controller auto-sleep timeout (Vader 4 Pro, DInput):
    /// 0 = never, 1..30 minutes, or the official presets 60/180
    SleepSet {
        /// Timeout in minutes: 0 (never), 1..30, or 60/180
        minutes: u8,
    },
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Status => {
            match flystation_ipc::request(&Request::Status, Duration::from_secs(2)) {
                Ok(resp) if resp.ok => {
                    let s = match resp.status {
                        Some(s) => s,
                        None => anyhow::bail!("демон не вернул статус при ok-ответе"),
                    };
                    println!(
                        "демон pid={} uptime={}мс устройство={} [{}]",
                        s.pid,
                        s.uptime_ms,
                        if s.device_connected {
                            "подключено"
                        } else {
                            "нет"
                        },
                        s.device_path.as_deref().unwrap_or("-")
                    );
                    println!(
                        "кадры={} Гц латентность p50={}мкс p95={}мкс max={}мкс{}",
                        s.frames_hz,
                        s.latency_p50_us,
                        s.latency_p95_us,
                        s.latency_max_us,
                        if s.polling_rate_hz > 0 {
                            format!(" частота опроса={} Гц", s.polling_rate_hz)
                        } else {
                            String::new()
                        }
                    );
                    if !s.output_device.is_empty() || s.output_error.is_some() {
                        println!(
                            "вывод={} виртуальный_пад={}{}",
                            if s.output_device.is_empty() {
                                "-"
                            } else {
                                s.output_device.as_str()
                            },
                            if s.virtual_pad_present {
                                "есть"
                            } else {
                                "нет"
                            },
                            match &s.output_error {
                                Some(e) => format!(" ошибка_виртуального_пада: {e}"),
                                None => String::new(),
                            }
                        );
                    }
                }
                Ok(resp) => {
                    anyhow::bail!("демон ответил ошибкой: {}", resp.error.unwrap_or_default());
                }
                Err(e) => {
                    anyhow::bail!("демон недоступен ({e}); запустите flystationd");
                }
            }
        }
        Command::Stop => {
            match flystation_ipc::request(&Request::Shutdown, Duration::from_secs(2)) {
                Ok(resp) if resp.ok => {
                    println!("демон останавливается (graceful shutdown)…");
                    // Wait for the daemon to actually exit (Drop releases
                    // HidHide/pads); the endpoint disappears with it.
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while Instant::now() < deadline {
                        if !flystation_ipc::daemon_available() {
                            println!("демон остановлен");
                            return Ok(());
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    anyhow::bail!("демон подтвердил Shutdown, но не остановился за 5 с")
                }
                Ok(resp) => {
                    anyhow::bail!("демон ответил ошибкой: {}", resp.error.unwrap_or_default());
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    println!("демон не запущен");
                }
                Err(e) => {
                    anyhow::bail!("демон недоступен ({e})");
                }
            }
        }
        Command::Info => {
            let devices = flydigi_proto::discovery::list()?;
            if devices.is_empty() {
                println!("Устройства Flydigi не найдены.");
            }
            for d in devices {
                println!(
                    "{:04x}:{:04x} iface={} {} [{}]",
                    d.vid,
                    d.pid,
                    d.interface,
                    d.product.unwrap_or_default(),
                    d.path
                );
            }
            query_device_info()?;
        }
        Command::Dump {
            raw,
            decoded,
            count,
            path,
        } => {
            guard_direct_hid(cli.force_direct)?;
            let dev = open_device(path)?;
            tracing::info!(count, "reading reports");

            let mut buf = [0u8; 64];
            for i in 0..count {
                let n = dev.read_timeout(&mut buf, 1000)?;
                if n == 0 {
                    println!("[{i}] timeout");
                    continue;
                }
                if decoded {
                    match flydigi_proto::v1::parse_input(&buf[..n]) {
                        Some(s) => println!(
                            "hat={} stick=({},{})/({},{}) trig={}/{} gyro=[{:.1},{:.1},{:.1}] [{}]",
                            s.hat,
                            s.lx,
                            s.ly,
                            s.rx,
                            s.ry,
                            s.lt,
                            s.rt,
                            s.gyro[0],
                            s.gyro[1],
                            s.gyro[2],
                            buttons_names(s.buttons).join(", ")
                        ),
                        None => println!("[{i}] не входной репорт"),
                    }
                } else if raw {
                    for (j, b) in buf[..n].iter().enumerate() {
                        if j > 0 {
                            print!(" ");
                        }
                        print!("{b:02x}");
                    }
                    println!();
                } else {
                    println!(
                        "[{i}] id={:02x} marker={:02x} len={n}",
                        buf[0],
                        buf.get(1).copied().unwrap_or(0)
                    );
                }
            }
        }
        Command::Buttons { secs } => {
            guard_direct_hid(cli.force_direct)?;
            let dev = open_device(None)?;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
            let mut buf = [0u8; 64];
            let mut last = [0u8; 4];
            let mut first = true;
            eprintln!("Нажимайте кнопки по одной; окно {secs}с. Печатаются изменения.");
            while std::time::Instant::now() < deadline {
                let n = dev.read_timeout(&mut buf, 200)?;
                if n < 11 {
                    continue;
                }
                let cur = [buf[7], buf[8], buf[9], buf[10]];
                if first || cur != last {
                    println!(
                        "b7={:02x} b8={:02x} b9={:02x} b10={:02x} | hat={} | [{}]",
                        cur[0],
                        cur[1],
                        cur[2],
                        cur[3],
                        flydigi_proto::Hat::from_nibble(cur[2]),
                        decode_buttons(cur).join(", ")
                    );
                    last = cur;
                    first = false;
                }
            }
        }
        Command::Rumble {
            left,
            right,
            left_trigger,
            right_trigger,
            secs,
        } => {
            let lt = left_trigger.unwrap_or(left);
            let rt = right_trigger.unwrap_or(right);
            match try_ipc_rumble(left, right, lt, rt, secs) {
                Ok(true) => {
                    // The daemon clamps IPC rumble duration to ten seconds.
                    let shown_secs = secs.min(10);
                    println!(
                        "вибрация {shown_secs}с через демон (left={left} right={right} lt={lt} rt={rt})"
                    );
                    std::thread::sleep(Duration::from_secs(secs));
                }
                Ok(false) => {
                    let dev = open_device(None)?;
                    println!(
                        "вибрация {secs}с напрямую (left={left} right={right} lt={lt} rt={rt})"
                    );
                    // V1 motors (Vader 2/2P) auto-stop: refresh the command
                    // every 50 ms while rumbling, otherwise it is a short
                    // pulse at any strength/duration (hardware 2026-12-15).
                    let deadline = Instant::now() + Duration::from_secs(secs);
                    let packet = flydigi_proto::v1::rumble_packet(left, right, lt, rt);
                    while Instant::now() < deadline {
                        dev.write(&packet)?;
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    dev.write(&flydigi_proto::v1::rumble_packet(0, 0, 0, 0))?;
                }
                Err(e) => anyhow::bail!(e),
            }
        }
        Command::Gyro { secs, angle } => {
            guard_direct_hid(cli.force_direct)?;
            let dev = open_device(None)?;
            let mut buf = [0u8; 64];
            let start = Instant::now();
            let deadline = start + Duration::from_secs(secs);
            let mut prev: Option<Instant> = None;
            let mut sum = [0f64; 3];
            let mut peak = [0i32; 3];
            let mut count = 0u64;
            eprintln!("Захват gyro {secs}с: неподвижно → поворот на {angle}° → неподвижно.");
            while Instant::now() < deadline {
                let n = dev.read_timeout(&mut buf, 200)?;
                if n < 31 {
                    continue;
                }
                let now = Instant::now();
                let g = flydigi_proto::v1::gyro_raw(&buf[..n]);
                for k in 0..3 {
                    peak[k] = peak[k].max(g[k].abs() as i32);
                }
                if let Some(p) = prev {
                    let dt = now.duration_since(p).as_secs_f64();
                    if dt > 0.0 && dt < 0.1 {
                        for k in 0..3 {
                            sum[k] += g[k] as f64 * dt;
                        }
                    }
                }
                prev = Some(now);
                count += 1;
            }
            let elapsed = start.elapsed().as_secs_f64();
            println!(
                "репортов={count} за {elapsed:.2}с (~{:.0} Гц)",
                count as f64 / elapsed
            );
            let names = ["pitch(26:27)", "yaw(18+20)", "roll(29:30)"];
            for k in 0..3 {
                let scale = if sum[k].abs() > 1.0 {
                    angle / sum[k]
                } else {
                    0.0
                };
                println!(
                    "{:14} integral={:10.2} LSB·s  peak={:6}  scale={:.5} °/с/LSB  full-scale={:.0} °/с",
                    names[k],
                    sum[k],
                    peak[k],
                    scale,
                    scale.abs() * 32768.0
                );
            }
        }
        Command::Passthrough { secs } => {
            guard_direct_hid(cli.force_direct)?;
            // Audit 2026-12-10, stage 6: the backend is selected via cfg; on other
            // OSes an honest refusal instead of an undefined branch without a backend.
            #[cfg(target_os = "linux")]
            run_passthrough(secs, platform::linux::LinuxOutput)?;
            #[cfg(target_os = "windows")]
            run_passthrough(secs, platform::windows::WindowsOutput)?;
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            anyhow::bail!("passthrough автономно на этой ОС не поддерживается (Windows — Фаза 9)");
        }
        Command::Fftest => {
            #[cfg(target_os = "linux")]
            {
                use evdev::{
                    EventType, FFEffectData, FFEffectKind, FFReplay, FFTrigger, InputEvent,
                };
                let (_path, mut dev) = evdev::enumerate()
                    .find(|(_, d)| d.name() == Some("FlyStation Virtual Pad"))
                    .ok_or_else(|| {
                        anyhow::anyhow!("виртуальный пад не найден (запустите passthrough)")
                    })?;
                let data = FFEffectData {
                    direction: 0,
                    trigger: FFTrigger {
                        button: 0,
                        interval: 0,
                    },
                    replay: FFReplay {
                        length: 2000,
                        delay: 0,
                    },
                    kind: FFEffectKind::Rumble {
                        strong_magnitude: 0xFFFF,
                        weak_magnitude: 0xFFFF,
                    },
                };
                let effect = dev.upload_ff_effect(data)?;
                let id = effect.id();
                dev.send_events(&[InputEvent::new(EventType::FORCEFEEDBACK.0, id, 1)])?;
                println!("вибрация 2с через виртуальный пад (FF → физический)...");
                std::thread::sleep(Duration::from_secs(2));
                dev.send_events(&[InputEvent::new(EventType::FORCEFEEDBACK.0, id, 0)])?;
            }
            // Audit 2026-12-10, stage 6: non-Linux is an error with a nonzero exit
            // code, not a "successful" print to stdout (scripts must not
            // consider the test passed).
            #[cfg(not(target_os = "linux"))]
            anyhow::bail!("fftest доступен только на Linux");
        }
        Command::Apply { profile } => {
            let text = std::fs::read_to_string(&profile)?;
            let mut parsed = input_engine::profile::Profile::parse_toml(&text)?;
            // Resolve Layer.rumble references to the global pattern library
            // before validation (otherwise "pattern not found" for a library reference).
            if let Ok(resp) =
                flystation_ipc::request(&Request::ListRumblePatterns, Duration::from_secs(2))
            {
                if resp.ok {
                    parsed.resolve_rumble_library(&resp.rumble_patterns.unwrap_or_default());
                }
            }
            parsed.validate().map_err(anyhow::Error::msg)?;
            match flystation_ipc::request(
                &Request::ApplyProfile {
                    toml: text,
                    stem: None,
                },
                Duration::from_secs(2),
            ) {
                Ok(resp) if resp.ok => println!(
                    "профиль применён: {}",
                    resp.profile_name.unwrap_or_else(|| parsed.name.clone())
                ),
                Ok(resp) => {
                    anyhow::bail!("демон отклонил профиль: {}", resp.error.unwrap_or_default())
                }
                Err(e) => anyhow::bail!("демон недоступен ({e}); запустите flystationd"),
            }
        }
        Command::Profiles => {
            match flystation_ipc::request(&Request::ListProfiles, Duration::from_secs(2)) {
                Ok(resp) if resp.ok => {
                    let profiles = resp.profile_summaries.unwrap_or_default();
                    if profiles.is_empty() {
                        println!("профили не найдены (~/.config/flystation/profiles)");
                    }
                    for p in profiles {
                        println!("{} ({})", p.stem, p.device);
                    }
                }
                Ok(resp) => {
                    anyhow::bail!("демон ответил ошибкой: {}", resp.error.unwrap_or_default());
                }
                Err(e) => {
                    anyhow::bail!("демон недоступен ({e}); запустите flystationd")
                }
            }
        }
        Command::CurrentProfile => {
            match flystation_ipc::request(&Request::CurrentProfile, Duration::from_secs(2)) {
                Ok(resp) if resp.ok => {
                    let name = resp
                        .profile_name
                        .ok_or_else(|| anyhow::anyhow!("демон не вернул имя профиля"))?;
                    println!("активный профиль: {name}");
                }
                Ok(resp) => {
                    anyhow::bail!("{}", resp.error.unwrap_or_default());
                }
                Err(e) => {
                    anyhow::bail!("демон недоступен ({e}); запустите flystationd")
                }
            }
        }
        Command::Settings { action } => match action {
            SettingsCommand::Show => match fetch_motion_settings() {
                Ok(settings) => print_motion_settings(&settings),
                Err(e) => anyhow::bail!("{e}"),
            },
            SettingsCommand::ResetVader4Pro => match fetch_motion_settings() {
                Ok(mut settings) => {
                    settings.gyro.invert_x = true;
                    settings.gyro.invert_y = true;
                    settings.gyro.sensitivity_x = 6.0;
                    settings.gyro.sensitivity_y = 6.0;
                    match send_motion_settings(settings) {
                        Ok(settings) => {
                            println!("настройки сброшены к проверенным значениям Vader 4 Pro и применены");
                            print_motion_settings(&settings);
                        }
                        Err(e) => anyhow::bail!("{e}"),
                    }
                }
                Err(e) => anyhow::bail!("{e}"),
            },
            SettingsCommand::Set {
                gyro_enabled,
                gyro_sensitivity_x,
                gyro_sensitivity_y,
                gyro_deadzone_dps,
                gyro_smoothing,
                gyro_invert_x,
                gyro_invert_y,
                gyro_invert_z,
                gyro_stick_side,
                gyro_stick_merge,
                gyro_stick_filter,
                gyro_stick_deadzone,
                gyro_stick_curve,
                gyro_game_deadzone,
                gyro_game_curve,
                stick_mouse_left_enabled,
                stick_mouse_left_sensitivity_x,
                stick_mouse_left_sensitivity_y,
                stick_mouse_left_deadzone,
                stick_mouse_left_invert_x,
                stick_mouse_left_invert_y,
                stick_mouse_right_enabled,
                stick_mouse_right_sensitivity_x,
                stick_mouse_right_sensitivity_y,
                stick_mouse_right_deadzone,
                stick_mouse_right_invert_x,
                stick_mouse_right_invert_y,
                mouse_stick_enabled,
                mouse_stick_sensitivity,
                mouse_stick_decay_ms,
                mouse_stick_invert_x,
                mouse_stick_invert_y,
            } => match fetch_motion_settings() {
                Ok(mut settings) => {
                    if let Some(v) = gyro_enabled {
                        settings.gyro.enabled = v;
                    }
                    if let Some(v) = gyro_sensitivity_x {
                        settings.gyro.sensitivity_x = v;
                    }
                    if let Some(v) = gyro_sensitivity_y {
                        settings.gyro.sensitivity_y = v;
                    }
                    if let Some(v) = gyro_deadzone_dps {
                        settings.gyro.deadzone_dps = v;
                    }
                    if let Some(v) = gyro_smoothing {
                        settings.gyro.smoothing = v;
                    }
                    if let Some(v) = gyro_invert_x {
                        settings.gyro.invert_x = v;
                    }
                    if let Some(v) = gyro_invert_y {
                        settings.gyro.invert_y = v;
                    }
                    if let Some(v) = gyro_invert_z {
                        settings.gyro.invert_z = v;
                    }
                    if let Some(side) = &gyro_stick_side {
                        settings.gyro.stick_side = match side.as_str() {
                            "left" => input_engine::stick_mouse::StickSide::Left,
                            "right" => input_engine::stick_mouse::StickSide::Right,
                            other => anyhow::bail!(
                                "--gyro-stick-side: ожидается left или right, получено {other}"
                            ),
                        };
                    }
                    if let Some(merge) = &gyro_stick_merge {
                        settings.gyro.stick_merge = match merge.as_str() {
                            "replace" => input_engine::gyro::GyroStickMerge::Replace,
                            "add" => input_engine::gyro::GyroStickMerge::Add,
                            other => anyhow::bail!(
                                "--gyro-stick-merge: ожидается replace или add, получено {other}"
                            ),
                        };
                    }
                    if let Some(v) = gyro_stick_filter {
                        settings.gyro.stick_filter = v;
                    }
                    if let Some(v) = gyro_stick_deadzone {
                        settings.gyro.stick_deadzone = v;
                    }
                    if let Some(v) = gyro_stick_curve {
                        settings.gyro.stick_curve = v;
                    }
                    if let Some(v) = gyro_game_deadzone {
                        settings.gyro.game_deadzone = v;
                    }
                    if let Some(v) = gyro_game_curve {
                        settings.gyro.game_curve = v;
                    }
                    if let Some(v) = stick_mouse_left_enabled {
                        settings.stick_to_mouse.left.enabled = v;
                    }
                    if let Some(v) = stick_mouse_left_sensitivity_x {
                        settings.stick_to_mouse.left.sensitivity_x = v;
                    }
                    if let Some(v) = stick_mouse_left_sensitivity_y {
                        settings.stick_to_mouse.left.sensitivity_y = v;
                    }
                    if let Some(v) = stick_mouse_left_deadzone {
                        settings.stick_to_mouse.left.deadzone = v;
                    }
                    if let Some(v) = stick_mouse_left_invert_x {
                        settings.stick_to_mouse.left.invert_x = v;
                    }
                    if let Some(v) = stick_mouse_left_invert_y {
                        settings.stick_to_mouse.left.invert_y = v;
                    }
                    if let Some(v) = stick_mouse_right_enabled {
                        settings.stick_to_mouse.right.enabled = v;
                    }
                    if let Some(v) = stick_mouse_right_sensitivity_x {
                        settings.stick_to_mouse.right.sensitivity_x = v;
                    }
                    if let Some(v) = stick_mouse_right_sensitivity_y {
                        settings.stick_to_mouse.right.sensitivity_y = v;
                    }
                    if let Some(v) = stick_mouse_right_deadzone {
                        settings.stick_to_mouse.right.deadzone = v;
                    }
                    if let Some(v) = stick_mouse_right_invert_x {
                        settings.stick_to_mouse.right.invert_x = v;
                    }
                    if let Some(v) = stick_mouse_right_invert_y {
                        settings.stick_to_mouse.right.invert_y = v;
                    }
                    if let Some(v) = mouse_stick_enabled {
                        settings.mouse_to_stick.enabled = v;
                    }
                    if let Some(v) = mouse_stick_sensitivity {
                        settings.mouse_to_stick.sensitivity = v;
                    }
                    if let Some(v) = mouse_stick_decay_ms {
                        settings.mouse_to_stick.decay_ms = v;
                    }
                    if let Some(v) = mouse_stick_invert_x {
                        settings.mouse_to_stick.invert_x = v;
                    }
                    if let Some(v) = mouse_stick_invert_y {
                        settings.mouse_to_stick.invert_y = v;
                    }
                    match send_motion_settings(settings) {
                        Ok(settings) => {
                            println!("настройки применены и сохранены в профиль");
                            print_motion_settings(&settings);
                        }
                        Err(e) => anyhow::bail!("{e}"),
                    }
                }
                Err(e) => anyhow::bail!("{e}"),
            },
        },
        Command::DeviceConfig { action } => {
            // Audit 2026-12-10 (stage 2): config reads/writes go through the daemon
            // (GetDeviceBlob/SetDeviceBlob). Direct HID is read-only with the daemon
            // stopped or --force-direct; direct writes have been removed.
            match action {
                DeviceConfigCommand::Show { config_id, path } => {
                    let blob = daemon_get_blob(false, config_id, path, cli.force_direct)?;
                    println!("прочитано байт: {}", blob.len());
                    // The V1 generation (Vader 2 / 2 Pro, version 0.1) has a separate
                    // layout; the V2 parser rejects it.
                    let back = if flydigi_proto::config::is_v1_config(&blob) {
                        let cfg = flydigi_proto::config::parse_config_v1(&blob)
                            .map_err(|e| anyhow::anyhow!("разбор не удался: {e}"))?;
                        println!(
                            "имя профиля: {}",
                            flydigi_proto::config::config_name_v1(&cfg.name_raw)
                        );
                        println!("{cfg:#?}");
                        flydigi_proto::config::serialize_config_v1(&cfg)
                    } else {
                        let cfg = flydigi_proto::config::parse_config(&blob)
                            .map_err(|e| anyhow::anyhow!("разбор не удался: {e}"))?;
                        println!("{cfg:#?}");
                        flydigi_proto::config::serialize_config(&cfg)
                    };
                    println!(
                        "roundtrip: {}",
                        if back == blob {
                            "OK (бит-в-бит)"
                        } else {
                            "НЕ СОВПАДАЕТ"
                        }
                    );
                }
                DeviceConfigCommand::Dump {
                    config_id,
                    file,
                    path,
                } => {
                    let blob = daemon_get_blob(false, config_id, path, cli.force_direct)?;
                    std::fs::write(&file, &blob)
                        .map_err(|e| anyhow::anyhow!("не удалось записать файл: {e}"))?;
                    println!("блоб сохранён: {} ({} байт)", file.display(), blob.len());
                }
                DeviceConfigCommand::Backup {
                    config_id,
                    file,
                    path,
                } => {
                    let blob = daemon_get_blob(false, config_id, path.clone(), cli.force_direct)?;
                    std::fs::write(&file, &blob)
                        .map_err(|e| anyhow::anyhow!("не удалось записать файл: {e}"))?;
                    println!("бэкап конфига: {} ({} байт)", file.display(), blob.len());
                    let mut led_file = file.clone();
                    led_file.set_extension("led.bin");
                    let led_blob = daemon_get_blob(true, config_id, path, cli.force_direct)
                        .map_err(|e| {
                            anyhow::anyhow!(
                                "LED-бэкап не сделан: {e} (основной бэкап сохранён в {})",
                                file.display()
                            )
                        })?;
                    std::fs::write(&led_file, &led_blob)
                        .map_err(|e| anyhow::anyhow!("не удалось записать LED-бэкап: {e}"))?;
                    println!(
                        "бэкап LED: {} ({} байт)",
                        led_file.display(),
                        led_blob.len()
                    );
                }
                DeviceConfigCommand::Restore {
                    config_id,
                    file,
                    path: _,
                    backup,
                    led,
                } => {
                    let new_blob = std::fs::read(&file)
                        .map_err(|e| anyhow::anyhow!("не удалось прочитать файл: {e}"))?;
                    // The V1 generation (Vader 2/2 Pro, version 0.1) is parsed
                    // by its own parser — the new parse_config rejects it.
                    if let Err(e) = if led {
                        flydigi_proto::config::parse_led_config(&new_blob).map(|_| ())
                    } else if flydigi_proto::config::is_v1_config(&new_blob) {
                        flydigi_proto::config::parse_config_v1(&new_blob).map(|_| ())
                    } else {
                        flydigi_proto::config::parse_config(&new_blob).map(|_| ())
                    } {
                        anyhow::bail!(
                            "файл не похож на {}-блоб: {e}",
                            if led { "LED" } else { "config" }
                        );
                    }
                    warn_backup_param_ignored(&backup);
                    let summary = daemon_write_blob(led, &new_blob, config_id)?;
                    println!(
                        "{} восстановлен из {} и подтверждён read-back:\n{summary}",
                        if led {
                            "LED-конфиг"
                        } else {
                            "конфиг"
                        },
                        file.display()
                    );
                }
                DeviceConfigCommand::LedShow { config_id, path } => {
                    let blob = daemon_get_blob(true, config_id, path, cli.force_direct)?;
                    println!("прочитано байт: {}", blob.len());
                    let cfg = flydigi_proto::config::parse_led_config(&blob)
                        .map_err(|e| anyhow::anyhow!("разбор не удался: {e}"))?;
                    println!("{cfg:#?}");
                }
                DeviceConfigCommand::SleepGet => {
                    let minutes = daemon_get_sleep_timeout()?;
                    println!(
                        "таймер сна: {} ({minutes} мин)",
                        sleep_timeout_label(minutes)
                    );
                }
                DeviceConfigCommand::SleepSet { minutes } => {
                    if !flydigi_proto::sleep::sleep_timeout_valid(minutes) {
                        anyhow::bail!(
                            "недопустимое значение таймера сна: {minutes}; допустимо 0..30 минут (0 = никогда), а также 60 и 180"
                        );
                    }
                    let confirmed = daemon_set_sleep_timeout(minutes)?;
                    println!(
                        "таймер сна установлен и подтверждён read-back: {} ({confirmed} мин)",
                        sleep_timeout_label(confirmed)
                    );
                }
            }
        }
        Command::Led { action } => match action {
            LedCommand::Show { config_id, path } => {
                let blob = daemon_get_blob(true, config_id, path, cli.force_direct)?;
                println!("прочитано байт: {}", blob.len());
                let cfg = flydigi_proto::config::parse_led_config(&blob)
                    .map_err(|e| anyhow::anyhow!("разбор не удался: {e}"))?;
                println!("{cfg:#?}");
            }
            LedCommand::Steady {
                color,
                brightness,
                config_id,
                path,
                backup,
            } => {
                let rgb = parse_hex_color(&color)?;
                let blob = daemon_get_blob(true, config_id, path, cli.force_direct)?;
                let mut cfg = flydigi_proto::config::parse_led_config(&blob)
                    .map_err(|e| anyhow::anyhow!("разбор LED-конфига не удался: {e}"))?;
                let brightness = brightness.unwrap_or(cfg.light_scale);
                if brightness > 100 {
                    anyhow::bail!("яркость вне диапазона 0..=100");
                }
                cfg.set_steady(rgb, brightness);
                let new_blob = flydigi_proto::config::serialize_led_write_blob(&cfg);
                warn_backup_param_ignored(&backup);
                let summary = daemon_write_blob(true, &new_blob, config_id)?;
                println!(
                    "LED steady #{:02X}{:02X}{:02X} применён и подтверждён read-back:\n{summary}",
                    rgb[0], rgb[1], rgb[2]
                );
            }
            LedCommand::Streamlined {
                speed,
                brightness,
                config_id,
                path,
                backup,
            } => {
                if speed > 100 {
                    anyhow::bail!("скорость вне диапазона 0..=100");
                }
                let blob = daemon_get_blob(true, config_id, path, cli.force_direct)?;
                let mut cfg = flydigi_proto::config::parse_led_config(&blob)
                    .map_err(|e| anyhow::anyhow!("разбор LED-конфига не удался: {e}"))?;
                let brightness = brightness.unwrap_or(cfg.light_scale);
                if brightness > 100 {
                    anyhow::bail!("яркость вне диапазона 0..=100");
                }
                cfg.set_streamlined(speed, brightness);
                let new_blob = flydigi_proto::config::serialize_led_write_blob(&cfg);
                warn_backup_param_ignored(&backup);
                let summary = daemon_write_blob(true, &new_blob, config_id)?;
                println!(
                    "LED streamlined speed={speed} применён и подтверждён read-back:\n{summary}"
                );
            }
        },
        Command::StickCurve { action } => match action {
            StickCurveCommand::Show { config_id, path } => {
                let blob = daemon_get_blob(false, config_id, path, cli.force_direct)?;
                // V1 generation: curves are JoyMapping (zero,p0x,p0y,p1x,p1y)×2,
                // there are no trigger curves in this layout.
                if flydigi_proto::config::is_v1_config(&blob) {
                    let cfg = flydigi_proto::config::parse_config_v1(&blob)
                        .map_err(|e| anyhow::anyhow!("разбор не удался: {e}"))?;
                    for (name, j) in [("left", &cfg.joy[0..5]), ("right", &cfg.joy[5..10])] {
                        println!(
                            "{name}: zero={} p0=({},{}) p1=({},{})",
                            j[0], j[1], j[2], j[3], j[4]
                        );
                    }
                    return Ok(());
                }
                let cfg = flydigi_proto::config::parse_config(&blob)
                    .map_err(|e| anyhow::anyhow!("разбор не удался: {e}"))?;
                for (name, c) in [
                    ("left", cfg.left_curve),
                    ("right", cfg.right_curve),
                    ("trigger-left", cfg.left_trigger_curve),
                    ("trigger-right", cfg.right_trigger_curve),
                ] {
                    println!(
                        "{name}: type={} zero={} p0=({},{}) p1=({},{}) end={}",
                        c.curve_type, c.zero, c.point0_x, c.point0_y, c.point1_x, c.point1_y, c.end
                    );
                }
            }
            StickCurveCommand::Set {
                target,
                curve_type,
                zero,
                point0_x,
                point0_y,
                point1_x,
                point1_y,
                end,
                config_id,
                path,
                backup,
            } => {
                if !matches!(
                    target.as_str(),
                    "left" | "right" | "trigger-left" | "trigger-right"
                ) {
                    anyhow::bail!(
                        "неизвестная кривая: {target} (left, right, trigger-left, trigger-right)"
                    );
                }
                let blob = daemon_get_blob(false, config_id, path, cli.force_direct)?;
                let mut cfg = flydigi_proto::config::parse_config(&blob)
                    .map_err(|e| anyhow::anyhow!("разбор конфига не удался: {e}"))?;
                let curve = match target.as_str() {
                    "left" => &mut cfg.left_curve,
                    "right" => &mut cfg.right_curve,
                    "trigger-left" => &mut cfg.left_trigger_curve,
                    _ => &mut cfg.right_trigger_curve,
                };
                if let Some(v) = curve_type {
                    curve.curve_type = v;
                }
                if let Some(v) = zero {
                    curve.zero = v;
                }
                if let Some(v) = point0_x {
                    curve.point0_x = v;
                }
                if let Some(v) = point0_y {
                    curve.point0_y = v;
                }
                if let Some(v) = point1_x {
                    curve.point1_x = v;
                }
                if let Some(v) = point1_y {
                    curve.point1_y = v;
                }
                if let Some(v) = end {
                    curve.end = v;
                }
                let new_blob = flydigi_proto::config::serialize_config(&cfg);
                warn_backup_param_ignored(&backup);
                let summary = daemon_write_blob(false, &new_blob, config_id)?;
                println!("кривая {target} применена и подтверждена read-back:\n{summary}");
            }
        },
        Command::Logs => print_logs()?,
    }
    Ok(())
}

/// Passthrough loop: physical pad → virtual via any PAL backend.
/// On Windows the backend is still a Phase 9 stub and `create_pad` will return
/// an honest Unsupported error before opening the device.
fn run_passthrough<B: OutputBackend>(secs: u64, backend: B) -> anyhow::Result<()> {
    let mut pad = backend.create_pad(vdev::PadModel::Xbox360)?;
    let dev = open_device(None)?;
    eprintln!(
        "passthrough {secs}с: физический → виртуальный пад. Проверьте gamepad tester / jstest."
    );
    let mut buf = [0u8; 64];
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut frames = 0u64;
    while Instant::now() < deadline {
        let n = dev.read_timeout(&mut buf, 5)?;
        if let Some(s) = flydigi_proto::v1::parse_input(&buf[..n]) {
            pad.send(&s)?;
            frames += 1;
        }
        // FF passthrough: rumble from the game → physical pad (0x0F).
        if let Some(cmd) = pad.poll_ff()? {
            let l = (cmd.left >> 8) as u8;
            let r = (cmd.right >> 8) as u8;
            let lt = (cmd.left_trigger >> 8) as u8;
            let rt = (cmd.right_trigger >> 8) as u8;
            dev.write(&flydigi_proto::v1::rumble_packet(l, r, lt, rt))?;
        }
    }
    println!("passthrough завершён: {frames} кадров");
    Ok(())
}

/// Direct hidraw access conflicts with the daemon's session (a second HID
/// owner; the device ignores commands during foreign traffic — config read
/// failures are documented in FIXES.txt). Commands that open the vendor
/// interface refuse while the daemon is running, except with --force-direct.
fn guard_direct_hid(force: bool) -> anyhow::Result<()> {
    if !force && flystation_ipc::daemon_available() {
        anyhow::bail!(
            "flystationd запущен: прямой доступ к hidraw конфликтует с сессией.\n\
             Используйте GUI или IPC-команды (status/apply/rumble/settings),\n\
             остановите демон или укажите --force-direct (отладка, на свой риск)."
        );
    }
    Ok(())
}

/// Whether the daemon is alive: the socket answers Ping.
fn daemon_running() -> bool {
    flystation_ipc::daemon_available()
}

/// The daemon's IPC endpoint exists (the daemon announced itself but may be
/// sick): in this case direct HID access is forbidden — the session may be
/// alive. Cross-platform: Unix socket file / Windows named pipe (audit
/// 2026-12-18, P2-1 — the old socket-only check was dead on Windows).
fn daemon_socket_present() -> bool {
    flystation_ipc::daemon_endpoint_present()
}

/// Delay before the next poll attempt: 250 ms, doubling up to a 2 s cap.
/// Polling a daemon that is still reading/writing the device should not
/// hammer it at a fixed rate for up to 3 minutes.
fn next_poll_delay(attempt: u32) -> Duration {
    let shift = attempt.min(3);
    Duration::from_millis(250 * (1u64 << shift))
}

/// Read the config blob through the daemon (GetDeviceBlob, polling until cached).
/// Direct reading only when there is no daemon (no socket) or --force-direct:
/// with a live socket a second HID owner conflicts with the session.
fn daemon_get_blob(
    led: bool,
    config_id: u8,
    path: Option<String>,
    force_direct: bool,
) -> anyhow::Result<Vec<u8>> {
    if daemon_running() {
        if config_id != 0 {
            anyhow::bail!(
                "config_id != 0 через демона не адресуется (демон читает config_id=0); \
                 для нестандартного config_id остановите демона и используйте --force-direct"
            );
        }
        let deadline = Instant::now() + Duration::from_secs(180);
        let mut first = true;
        let mut attempt = 0u32;
        loop {
            let req = Request::GetDeviceBlob { led, force: first };
            first = false;
            match flystation_ipc::request(&req, Duration::from_secs(2)) {
                Ok(resp) if resp.ok => {
                    if let Some(blob) = resp.device_blob {
                        return Ok(blob);
                    }
                    anyhow::bail!("демон не вернул блоб при ok-ответе");
                }
                Ok(resp) => {
                    let e = resp.error.unwrap_or_default();
                    if e.contains("читается из устройства") {
                        if Instant::now() >= deadline {
                            anyhow::bail!("таймаут чтения конфига через демона: {e}");
                        }
                        std::thread::sleep(next_poll_delay(attempt));
                        attempt += 1;
                        continue;
                    }
                    anyhow::bail!("{e}");
                }
                Err(e) => {
                    anyhow::bail!("демон недоступен ({e}); запустите flystationd")
                }
            }
        }
    }
    if daemon_socket_present() && !force_direct {
        anyhow::bail!(
            "сокет демона есть, но демон не отвечает: прямой доступ к HID \
             во время его возможной сессии запрещён (или --force-direct для отладки)"
        );
    }
    read_device_blob(path, led, config_id)
}

/// Write the config blob only through the daemon (SetDeviceBlob + polling
/// the summary): the safety model, intent journal and rollback live in the daemon —
/// direct writing from the CLI has been removed (audit 2026-12-10, stage 2).
fn daemon_write_blob(led: bool, blob: &[u8], config_id: u8) -> anyhow::Result<String> {
    if config_id != 0 {
        anyhow::bail!("config_id != 0 через демона не адресуется (демон пишет config_id=0)");
    }
    if !daemon_running() {
        anyhow::bail!("запустите flystationd: запись конфига из CLI идёт только через демона");
    }
    match flystation_ipc::request(
        &Request::SetDeviceBlob {
            led,
            blob: blob.to_vec(),
        },
        Duration::from_secs(2),
    ) {
        Ok(resp) if resp.ok => {}
        Ok(resp) => {
            anyhow::bail!(
                "демон отклонил запись конфига: {}",
                resp.error.unwrap_or_default()
            )
        }
        Err(e) => anyhow::bail!("демон недоступен ({e}); запустите flystationd"),
    }
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut attempt = 0u32;
    loop {
        let req = if led {
            Request::GetLedConfig { force: false }
        } else {
            Request::GetDeviceConfig { force: false }
        };
        match flystation_ipc::request(&req, Duration::from_secs(2)) {
            Ok(resp) if resp.ok => {
                let summary = if led {
                    resp.led_summary
                } else {
                    resp.device_summary
                };
                if let Some(summary) = summary {
                    return Ok(summary);
                }
                anyhow::bail!("демон не вернул сводку при ok-ответе");
            }
            Ok(resp) => {
                let e = resp.error.unwrap_or_default();
                if e.contains("читается из устройства") || e.contains("повторите")
                {
                    if Instant::now() >= deadline {
                        anyhow::bail!("таймаут ожидания записи конфига: {e}");
                    }
                    std::thread::sleep(next_poll_delay(attempt));
                    attempt += 1;
                    continue;
                }
                anyhow::bail!("{e}");
            }
            Err(e) => anyhow::bail!("демон недоступен ({e}); запустите flystationd"),
        }
    }
}

fn sleep_timeout_label(minutes: u8) -> String {
    match minutes {
        0 => "никогда".to_string(),
        60 => "через 1 час".to_string(),
        180 => "через 3 часа".to_string(),
        n => {
            let word = if (11..=14).contains(&(n % 100)) {
                "минут"
            } else {
                match n % 10 {
                    1 => "минуту",
                    2..=4 => "минуты",
                    _ => "минут",
                }
            };
            format!("через {n} {word}")
        }
    }
}

/// Read the auto-sleep timeout via the daemon (GetSleepTimeout), polling while
/// the daemon's session performs the hardware status read.
fn daemon_get_sleep_timeout() -> anyhow::Result<u8> {
    if !daemon_running() {
        anyhow::bail!("запустите flystationd: чтение таймера сна идёт только через демона");
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut force = true;
    let mut attempt = 0u32;
    loop {
        match flystation_ipc::request(&Request::GetSleepTimeout { force }, Duration::from_secs(2)) {
            Ok(resp) if resp.ok => {
                return resp
                    .sleep_timeout_minutes
                    .ok_or_else(|| anyhow::anyhow!("демон не вернул значение таймера сна"));
            }
            Ok(resp) => {
                let e = resp.error.unwrap_or_default();
                if e.contains("читается из устройства") {
                    if Instant::now() >= deadline {
                        anyhow::bail!("таймаут чтения таймера сна через демона: {e}");
                    }
                    force = false;
                    std::thread::sleep(next_poll_delay(attempt));
                    attempt += 1;
                    continue;
                }
                anyhow::bail!("{e}");
            }
            Err(e) => anyhow::bail!("демон недоступен ({e}); запустите flystationd"),
        }
    }
}

/// Write the auto-sleep timeout through the daemon (SetSleepTimeout + poll
/// GetSleepTimeout until the operation's read-back confirms the value or the
/// daemon reports a rollback/error).
fn daemon_set_sleep_timeout(minutes: u8) -> anyhow::Result<u8> {
    if !daemon_running() {
        anyhow::bail!("запустите flystationd: запись таймера сна идёт только через демона");
    }
    match flystation_ipc::request(
        &Request::SetSleepTimeout { minutes },
        Duration::from_secs(2),
    ) {
        Ok(resp) if resp.ok => {}
        Ok(resp) => anyhow::bail!(
            "демон отклонил запись таймера сна: {}",
            resp.error.unwrap_or_default()
        ),
        Err(e) => anyhow::bail!("демон недоступен ({e}); запустите flystationd"),
    }
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut attempt = 0u32;
    loop {
        match flystation_ipc::request(
            &Request::GetSleepTimeout { force: false },
            Duration::from_secs(2),
        ) {
            Ok(resp) if resp.ok => {
                let confirmed = resp
                    .sleep_timeout_minutes
                    .ok_or_else(|| anyhow::anyhow!("демон не вернул значение таймера сна"))?;
                return Ok(confirmed);
            }
            Ok(resp) => {
                let e = resp.error.unwrap_or_default();
                if e.contains("читается из устройства") {
                    if Instant::now() >= deadline {
                        anyhow::bail!("таймаут ожидания записи таймера сна: {e}");
                    }
                    std::thread::sleep(next_poll_delay(attempt));
                    attempt += 1;
                    continue;
                }
                anyhow::bail!("{e}");
            }
            Err(e) => anyhow::bail!("демон недоступен ({e}); запустите flystationd"),
        }
    }
}

fn warn_backup_param_ignored(backup: &Option<PathBuf>) {
    if backup.is_some() {
        eprintln!(
            "предупреждение: бэкап делает демон в свой каталог device-backups, \
             параметр --backup игнорируется (путь бэкапа — в сводке итога)"
        );
    }
}

/// Last lines of the daemon log (flystation_ipc::log_dir: XDG state on Linux,
/// %LOCALAPPDATA%\flystation\logs on Windows).
fn print_logs() -> anyhow::Result<()> {
    let log_dir = flystation_ipc::log_dir()
        .ok_or_else(|| anyhow::anyhow!("не найден каталог состояния пользователя"))?;
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(&log_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    if newest.as_ref().map(|(t, _)| modified > *t).unwrap_or(true) {
                        newest = Some((modified, path));
                    }
                }
            }
        }
    }
    match newest {
        Some((_, path)) => {
            let text = std::fs::read_to_string(&path)?;
            // writeln! instead of println!: a pipe to head cuts off stdout —
            // do not panic on EPIPE, just finish the output.
            use std::io::Write;
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            if writeln!(out, "— {} —", path.display()).is_err() {
                return Ok(());
            }
            let lines: Vec<&str> = text.lines().collect();
            let start = lines.len().saturating_sub(100);
            for line in &lines[start..] {
                if writeln!(out, "{line}").is_err() {
                    break;
                }
            }
            Ok(())
        }
        None => {
            println!("логи пока не найдены в {}", log_dir.display());
            Ok(())
        }
    }
}

/// Current gyro/mouse settings of the active profile via IPC.
fn fetch_motion_settings() -> anyhow::Result<flystation_ipc::MotionSettings> {
    match flystation_ipc::request(&Request::GetMotionSettings, Duration::from_secs(2)) {
        Ok(resp) if resp.ok => resp
            .motion_settings
            .ok_or_else(|| anyhow::anyhow!("демон не вернул настройки")),
        Ok(resp) => anyhow::bail!("демон отклонил запрос: {}", resp.error.unwrap_or_default()),
        Err(e) => anyhow::bail!("демон недоступен ({e}); запустите flystationd"),
    }
}

/// Send settings to the daemon: it validates, saves the TOML and applies on the fly.
fn send_motion_settings(
    settings: flystation_ipc::MotionSettings,
) -> anyhow::Result<flystation_ipc::MotionSettings> {
    match flystation_ipc::request(
        &Request::SetMotionSettings { settings },
        Duration::from_secs(2),
    ) {
        Ok(resp) if resp.ok => resp
            .motion_settings
            .ok_or_else(|| anyhow::anyhow!("демон не вернул применённые настройки")),
        Ok(resp) => anyhow::bail!(
            "демон отклонил настройки: {}",
            resp.error.unwrap_or_default()
        ),
        Err(e) => anyhow::bail!("демон недоступен ({e}); запустите flystationd"),
    }
}

fn print_motion_settings(settings: &flystation_ipc::MotionSettings) {
    let g = &settings.gyro;
    println!(
        "[gyro] enabled={} target={:?} sensitivity_x={} sensitivity_y={} deadzone_dps={} smoothing={} invert_x={} invert_y={} invert_z={} activation_button={:?} activation_invert={}",
        g.enabled, g.target, g.sensitivity_x, g.sensitivity_y, g.deadzone_dps, g.smoothing, g.invert_x, g.invert_y, g.invert_z, g.activation_button, g.activation_invert
    );
    println!(
        "[gyro.stick] side={:?} merge={:?} full_scale_dps={} filter={} deadzone={} curve={} game_deadzone={} game_curve={}",
        g.stick_side,
        g.stick_merge,
        g.stick_full_scale_dps,
        g.stick_filter,
        g.stick_deadzone,
        g.stick_curve,
        g.game_deadzone,
        g.game_curve
    );
    for (label, side) in [
        ("left", &settings.stick_to_mouse.left),
        ("right", &settings.stick_to_mouse.right),
    ] {
        println!(
            "[stick_to_mouse.{label}] enabled={} sensitivity_x={} sensitivity_y={} deadzone={} invert_x={} invert_y={}",
            side.enabled, side.sensitivity_x, side.sensitivity_y, side.deadzone, side.invert_x, side.invert_y
        );
    }
    let m = &settings.mouse_to_stick;
    println!(
        "[mouse_to_stick] enabled={} target={:?} sensitivity={} decay_ms={} invert_x={} invert_y={}",
        m.enabled, m.target, m.sensitivity, m.decay_ms, m.invert_x, m.invert_y
    );
}

/// Read the device's config blob directly over HID (commands 235/229):
/// a request, then collecting packets with `ConfigReader` until a 5-second timeout.
/// Read-only — there are no device writes here.
fn read_device_blob(path: Option<String>, led: bool, config_id: u8) -> anyhow::Result<Vec<u8>> {
    let dev = open_device(path)?;
    read_blob_from(&dev, led, config_id)
}

/// Read the blob from an already opened device (commands 235/229).
/// The device ignores a request that arrives right after the previous
/// transfer: on hardware, LED after the main config gave 0 packets without
/// a pause and all 49 after 0.2 s. So on failure, pause 300 ms
/// and retry the request, up to 3 attempts.
fn read_blob_from(dev: &hidapi::HidDevice, led: bool, config_id: u8) -> anyhow::Result<Vec<u8>> {
    use flydigi_proto::config::{read_config_request, ConfigReader};
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
        dev.write(&read_config_request(led, config_id))?;
        let mut reader = ConfigReader::new(led);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0u8; 64];
        while Instant::now() < deadline {
            let n = dev.read_timeout(&mut buf, 500)?;
            if n == 0 {
                continue;
            }
            reader.feed(&buf[..n], led);
            if reader.is_finished() {
                break;
            }
        }
        if let Some(data) = reader.data() {
            return Ok(data.to_vec());
        }
        tracing::warn!(
            attempt,
            "чтение конфига не собралось, повтор запроса после паузы"
        );
    }
    anyhow::bail!("устройство не прислало все пакеты конфига за 3 попытки")
}

/// Writing the blob in 234/231 packets: each packet waits for an ACK up to 3 s,
/// Comparing the written blob with the read-back: lengths may differ
/// (LED reads as 490 bytes, writes 470–500), so the common prefix
/// Write safety model (Phase 5 p5-2): read the current blob and save it
/// to a backup file (if specified), write the new one, re-read and compare;
/// Parse an RRGGBB or #RRGGBB color for the led command.
fn parse_hex_color(s: &str) -> anyhow::Result<[u8; 3]> {
    let h = s.strip_prefix('#').unwrap_or(s);
    if h.len() != 6 {
        anyhow::bail!("ожидается цвет RRGGBB или #RRGGBB");
    }
    let v =
        u32::from_str_radix(h, 16).map_err(|_| anyhow::anyhow!("некорректный hex-цвет: {s}"))?;
    Ok([
        ((v >> 16) & 0xFF) as u8,
        ((v >> 8) & 0xFF) as u8,
        (v & 0xFF) as u8,
    ])
}

/// Rumble through the daemon. Ok(true) — done via IPC; Ok(false) —
/// the daemon is not running, direct access is allowed; Err — the daemon is running but refused:
/// direct access is not allowed, a second hidraw owner conflicts with the session.
fn try_ipc_rumble(
    left: u8,
    right: u8,
    left_trigger: u8,
    right_trigger: u8,
    secs: u64,
) -> Result<bool, String> {
    let req = Request::Rumble {
        left,
        right,
        left_trigger,
        right_trigger,
        duration_ms: secs.saturating_mul(1000),
    };
    match flystation_ipc::request(&req, Duration::from_secs(2)) {
        Ok(resp) if resp.ok => Ok(true),
        Ok(resp) => Err(format!(
            "демон отклонил rumble: {}",
            resp.error.unwrap_or_default()
        )),
        Err(e) => {
            // Audit 2026-12-10: an IPC transport error ≠ "no daemon".
            // If the socket exists, the daemon may hold a session — direct
            // rumble by a second HID owner is forbidden.
            if daemon_socket_present() {
                Err(format!(
                    "демон недоступен ({e}), но его сокет существует: прямой rumble запрещён (сессия может быть жива)"
                ))
            } else {
                tracing::debug!(error = %e, "IPC недоступен и сокета нет, rumble напрямую");
                Ok(false)
            }
        }
    }
}

/// Requests device info (0xEC) and prints the response.
/// Via IPC to the daemon; directly over hidraw only when the daemon is NOT
/// running (with a running daemon a second HID owner conflicts with
/// the session, and the 0xEC response is already caught by the daemon's main loop).
fn query_device_info() -> anyhow::Result<()> {
    match flystation_ipc::request(&Request::DeviceInfo, Duration::from_secs(2)) {
        Ok(resp) if resp.ok => {
            if let Some(i) = resp.device_info {
                println!(
                    "DeviceType={} model={} fw={:04x} battery={} cpu={} connection={} sensor={} mac={:02x?} (через демон)",
                    i.device_type,
                    flydigi_proto::v1::V1Model::from_device_type(i.device_type as u8).name(),
                    i.firmware,
                    i.battery,
                    i.cpu,
                    if i.connection == 0 { "dongle" } else { "wired" },
                    i.sensor,
                    i.mac
                );
            }
            return Ok(());
        }
        Ok(resp) => {
            anyhow::bail!(
                "демон: {}",
                resp.error
                    .unwrap_or_else(|| "device info недоступна".into())
            );
        }
        Err(e) => {
            // Audit 2026-12-10: direct fallback only when the daemon is
            // definitely absent (no socket). If the socket exists but IPC is dead,
            // a second hidraw owner is forbidden.
            if daemon_socket_present() {
                anyhow::bail!(
                    "демон недоступен ({e}), но его сокет существует: прямой запрос info запрещён"
                );
            }
            tracing::debug!(error = %e, "сокета демона нет, device info напрямую");
        }
    }
    let dev = open_device(None)?;
    dev.write(&flydigi_proto::v1::device_info_request())?;
    let mut buf = [0u8; 64];
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        match dev.read_timeout(&mut buf, 200) {
            Ok(n) if n >= 16 && flydigi_proto::v1::is_info_response(&buf[..n]) => {
                let i = flydigi_proto::v1::parse_device_info(&buf[..n]);
                println!(
                    "DeviceType={} model={} fw={:04x} battery={} cpu={} connection={} sensor={} mac={:02x?}",
                    i.device_type,
                    flydigi_proto::v1::V1Model::from_device_type(i.device_type).name(),
                    i.firmware,
                    i.battery,
                    i.cpu,
                    if i.connection == 0 { "dongle" } else { "wired" },
                    i.sensor,
                    i.mac
                );
                return Ok(());
            }
            Ok(_) => {}
            Err(e) => {
                anyhow::bail!("ошибка чтения device info: {e}");
            }
        }
    }
    anyhow::bail!("device info: нет ответа за 2с");
}

/// Opens the specified hidraw or the vendor interface (iface 2) of the first Flydigi V1.
fn open_device(path: Option<String>) -> anyhow::Result<hidapi::HidDevice> {
    let api = hidapi::HidApi::new()?;
    let target = match path {
        Some(p) => p,
        None => flydigi_proto::discovery::vendor_path(&flydigi_proto::discovery::list()?)
            .ok_or_else(|| anyhow::anyhow!("vendor-интерфейс (usage page 0xFFA0) не найден"))?,
    };
    let cpath = std::ffi::CString::new(target)?;
    Ok(api.open_path(&cpath)?)
}

/// Names of pressed buttons from the DeviceState flags.
fn buttons_names(b: flydigi_proto::Buttons) -> Vec<&'static str> {
    use flydigi_proto::Buttons as B;
    let mut v = Vec::new();
    for (flag, name) in [
        (B::A, "A"),
        (B::B, "B"),
        (B::X, "X"),
        (B::Y, "Y"),
        (B::LB, "LB"),
        (B::RB, "RB"),
        (B::LS, "LS"),
        (B::RS, "RS"),
        (B::START, "Start"),
        (B::BACK, "Back"),
        (B::GUIDE, "Home"),
        (B::M1, "M1"),
        (B::M2, "M2"),
        (B::M3, "M3"),
        (B::M4, "M4"),
        (B::C, "C"),
        (B::Z, "Z"),
        (B::LT_DIGITAL, "LT"),
        (B::RT_DIGITAL, "RT"),
    ] {
        if b.contains(flag) {
            v.push(name);
        }
    }
    v
}

/// Decode button names from raw bytes (SDL map, confirmed).
fn decode_buttons(b: [u8; 4]) -> Vec<&'static str> {
    let mut v = Vec::new();
    let mut add = |byte: u8, mask: u8, name: &'static str| {
        if byte & mask != 0 {
            v.push(name);
        }
    };
    add(b[0], 0x01, "C");
    add(b[0], 0x02, "Z");
    add(b[0], 0x04, "M1");
    add(b[0], 0x08, "M2");
    add(b[0], 0x10, "M3");
    add(b[0], 0x20, "M4");
    add(b[1], 0x01, "+");
    add(b[1], 0x08, "Home");
    add(b[2], 0x10, "A");
    add(b[2], 0x20, "B");
    add(b[2], 0x40, "Back");
    add(b[2], 0x80, "X");
    add(b[3], 0x01, "Y");
    add(b[3], 0x02, "Start");
    add(b[3], 0x04, "LB");
    add(b[3], 0x08, "RB");
    add(b[3], 0x10, "LT");
    add(b[3], 0x20, "RT");
    add(b[3], 0x40, "LS");
    add(b[3], 0x80, "RS");
    v
}

/// Audit 2026-12-13 (P3-8): pure CLI functions. Behavior with IPC
/// (guard, exit codes, writing through the daemon) is in tests/cli.rs on a mock socket.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_delay_doubles_and_caps() {
        assert_eq!(next_poll_delay(0), Duration::from_millis(250));
        assert_eq!(next_poll_delay(1), Duration::from_millis(500));
        assert_eq!(next_poll_delay(2), Duration::from_millis(1000));
        assert_eq!(next_poll_delay(3), Duration::from_millis(2000));
        assert_eq!(next_poll_delay(10), Duration::from_millis(2000));
    }

    #[test]
    fn hex_color_parses_with_and_without_hash() {
        assert_eq!(parse_hex_color("ff8000").unwrap(), [255, 128, 0]);
        assert_eq!(parse_hex_color("#00FF00").unwrap(), [0, 255, 0]);
        assert!(parse_hex_color("ff00").is_err());
        assert!(parse_hex_color("zzzzzz").is_err());
        assert!(parse_hex_color("ff00ff00").is_err());
    }

    #[test]
    fn decode_buttons_matches_sdl_map() {
        assert!(decode_buttons([0, 0, 0, 0]).is_empty());
        assert_eq!(decode_buttons([0x04, 0, 0x10, 0]), vec!["M1", "A"]);
        assert_eq!(
            decode_buttons([0x01, 0x08, 0, 0x02]),
            vec!["C", "Home", "Start"]
        );
    }

    #[test]
    fn buttons_names_lists_pressed_only() {
        let names = buttons_names(flydigi_proto::Buttons::A | flydigi_proto::Buttons::M1);
        assert_eq!(names, vec!["A", "M1"]);
        assert!(buttons_names(flydigi_proto::Buttons::empty()).is_empty());
    }

    #[test]
    fn sleep_timeout_labels_cover_slider_and_never() {
        assert_eq!(sleep_timeout_label(0), "никогда");
        assert_eq!(sleep_timeout_label(1), "через 1 минуту");
        assert_eq!(sleep_timeout_label(2), "через 2 минуты");
        assert_eq!(sleep_timeout_label(5), "через 5 минут");
        assert_eq!(sleep_timeout_label(11), "через 11 минут");
        assert_eq!(sleep_timeout_label(21), "через 21 минуту");
        assert_eq!(sleep_timeout_label(30), "через 30 минут");
        assert_eq!(sleep_timeout_label(60), "через 1 час");
        assert_eq!(sleep_timeout_label(180), "через 3 часа");
    }

    #[test]
    fn force_direct_skips_daemon_guard() {
        // --force-direct does not go to IPC even with a live daemon.
        assert!(guard_direct_hid(true).is_ok());
    }
}
