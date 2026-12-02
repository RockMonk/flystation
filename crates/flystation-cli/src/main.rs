//! FlyStation CLI (каркас). Команды реализуются по фазам.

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
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Показать подключённые устройства Flydigi
    Info,
    /// Статус демона через IPC (pid, uptime, устройство, метрики латентности)
    Status,
    /// Дамп HID-репортов (sniffer, Фаза 0)
    Dump {
        /// Печатать сырые байты
        #[arg(short, long)]
        raw: bool,
        /// Декодировать полное состояние (кнопки/стики/триггеры/gyro)
        #[arg(short, long)]
        decoded: bool,
        /// Число репортов
        #[arg(short, long, default_value_t = 20)]
        count: usize,
        /// Путь к hidraw (по умолчанию vendor-интерфейс, iface 2)
        #[arg(short, long)]
        path: Option<String>,
    },
    /// Интерактивная проверка карты кнопок: печатает изменения при нажатиях (Фаза 0)
    Buttons {
        /// Окно захвата, секунд
        #[arg(short, long, default_value_t = 30)]
        secs: u64,
    },
    /// Захват gyro с интеграцией для измерения масштаба (Фаза 0)
    Gyro {
        /// Окно захвата, секунд
        #[arg(short, long, default_value_t = 12)]
        secs: u64,
        /// Известный угол поворота, градусы
        #[arg(short, long, default_value_t = 360.0)]
        angle: f64,
    },
    /// Passthrough: физический пад → виртуальный (uinput), Фаза 2
    Passthrough {
        /// Длительность, секунд
        #[arg(short, long, default_value_t = 60)]
        secs: u64,
    },
    /// Тест вибрации через виртуальный пад (FF-путь), Linux
    Fftest,
    /// Применить профиль
    Apply { profile: PathBuf },
    /// Список профилей, известных демону
    Profiles,
    /// Имя активного профиля демона
    CurrentProfile,
    /// Тест вибрации
    Rumble {
        #[arg(default_value_t = 128)]
        left: u8,
        #[arg(default_value_t = 128)]
        right: u8,
        /// Длительность, секунд
        #[arg(short, long, default_value_t = 2)]
        secs: u64,
        /// Сила левого триггера (по умолчанию = left)
        #[arg(long)]
        left_trigger: Option<u8>,
        /// Сила правого триггера (по умолчанию = right)
        #[arg(long)]
        right_trigger: Option<u8>,
    },
    /// Управление подсветкой
    Led { mode: String },
    /// Показать логи
    Logs,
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
                    let s = resp.status.expect("status при ok");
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
                        "кадры={} Гц латентность p50={}мкс p95={}мкс max={}мкс",
                        s.frames_hz, s.latency_p50_us, s.latency_p95_us, s.latency_max_us
                    );
                }
                Ok(resp) => {
                    println!("демон ответил ошибкой: {}", resp.error.unwrap_or_default());
                }
                Err(e) => {
                    println!("демон недоступен ({e}); запустите flystationd");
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
            query_device_info();
        }
        Command::Dump {
            raw,
            decoded,
            count,
            path,
        } => {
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
                            "hat={:?} stick=({},{})/({},{}) trig={}/{} gyro=[{:.1},{:.1},{:.1}] [{}]",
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
                        hat_name(cur[2] & 0x0f),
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
            if try_ipc_rumble(left, right, lt, rt, secs) {
                println!(
                    "вибрация {secs}с через демон (left={left} right={right} lt={lt} rt={rt})"
                );
                std::thread::sleep(Duration::from_secs(secs));
            } else {
                let dev = open_device(None)?;
                dev.write(&flydigi_proto::v1::rumble_packet(left, right, lt, rt))?;
                println!("вибрация {secs}с напрямую (left={left} right={right} lt={lt} rt={rt})");
                std::thread::sleep(Duration::from_secs(secs));
                dev.write(&flydigi_proto::v1::rumble_packet(0, 0, 0, 0))?;
            }
        }
        Command::Gyro { secs, angle } => {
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
            #[cfg(target_os = "linux")]
            let backend = platform::linux::LinuxOutput;
            #[cfg(target_os = "windows")]
            let backend = platform::windows::WindowsOutput;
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
                // FF-passthrough: вибрация из игры → физический пад (0x0F).
                if let Some(cmd) = pad.poll_ff()? {
                    let l = (cmd.left >> 8) as u8;
                    let r = (cmd.right >> 8) as u8;
                    let lt = (cmd.left_trigger >> 8) as u8;
                    let rt = (cmd.right_trigger >> 8) as u8;
                    dev.write(&flydigi_proto::v1::rumble_packet(l, r, lt, rt))?;
                }
            }
            println!("passthrough завершён: {frames} кадров");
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
            #[cfg(not(target_os = "linux"))]
            println!("fftest доступен только на Linux");
        }
        Command::Apply { profile } => {
            let text = std::fs::read_to_string(&profile)?;
            let parsed = input_engine::profile::Profile::from_toml(&text)?;
            parsed.validate().map_err(anyhow::Error::msg)?;
            match flystation_ipc::request(
                &Request::ApplyProfile { toml: text },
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
                    let profiles = resp.profiles.unwrap_or_default();
                    if profiles.is_empty() {
                        println!("профили не найдены (~/.config/flystation/profiles)");
                    }
                    for name in profiles {
                        println!("{name}");
                    }
                }
                Ok(resp) => {
                    println!("демон ответил ошибкой: {}", resp.error.unwrap_or_default());
                }
                Err(e) => println!("демон недоступен ({e}); запустите flystationd"),
            }
        }
        Command::CurrentProfile => {
            match flystation_ipc::request(&Request::CurrentProfile, Duration::from_secs(2)) {
                Ok(resp) if resp.ok => println!(
                    "активный профиль: {}",
                    resp.profile_name.unwrap_or_default()
                ),
                Ok(resp) => {
                    println!("{}", resp.error.unwrap_or_default());
                }
                Err(e) => println!("демон недоступен ({e}); запустите flystationd"),
            }
        }
        cmd => tracing::info!(?cmd, "команда ещё не реализована (каркас)"),
    }
    Ok(())
}

/// Rumble через демона, если он запущен. Возвращает true при успехе IPC.
fn try_ipc_rumble(left: u8, right: u8, left_trigger: u8, right_trigger: u8, secs: u64) -> bool {
    let req = Request::Rumble {
        left,
        right,
        left_trigger,
        right_trigger,
        duration_ms: secs.saturating_mul(1000),
    };
    match flystation_ipc::request(&req, Duration::from_secs(2)) {
        Ok(resp) if resp.ok => true,
        Ok(resp) => {
            tracing::warn!(error = ?resp.error, "демон отклонил rumble, пробую напрямую");
            false
        }
        Err(e) => {
            tracing::debug!(error = %e, "IPC недоступен, rumble напрямую");
            false
        }
    }
}

/// Запрашивает device info (0xEC) и печатает ответ.
/// Сначала пробует IPC к демону, при его отсутствии — напрямую по hidraw.
fn query_device_info() {
    if let Ok(resp) = flystation_ipc::request(&Request::DeviceInfo, Duration::from_secs(2)) {
        if resp.ok {
            if let Some(i) = resp.device_info {
                println!(
                    "DeviceType={} fw={:04x} battery={} cpu={} connection={} sensor={} mac={:02x?} (через демон)",
                    i.device_type,
                    i.firmware,
                    i.battery,
                    i.cpu,
                    if i.connection == 0 { "dongle" } else { "wired" },
                    i.sensor,
                    i.mac
                );
                return;
            }
        } else if let Some(err) = resp.error {
            tracing::warn!(error = %err, "IPC device info недоступна, пробую напрямую");
        }
    }
    let dev = match open_device(None) {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!(error = %e, "vendor-интерфейс недоступен");
            return;
        }
    };
    if let Err(e) = dev.write(&flydigi_proto::v1::device_info_request()) {
        tracing::warn!(error = %e, "не удалось отправить запрос info");
        return;
    }
    let mut buf = [0u8; 64];
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        match dev.read_timeout(&mut buf, 200) {
            Ok(n) if n >= 16 && flydigi_proto::v1::is_info_response(&buf[..n]) => {
                let i = flydigi_proto::v1::parse_device_info(&buf[..n]);
                println!(
                    "DeviceType={} fw={:04x} battery={} cpu={} connection={} sensor={} mac={:02x?}",
                    i.device_type,
                    i.firmware,
                    i.battery,
                    i.cpu,
                    if i.connection == 0 { "dongle" } else { "wired" },
                    i.sensor,
                    i.mac
                );
                return;
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(error = %e, "ошибка чтения");
                return;
            }
        }
    }
    println!("device info: нет ответа за 2с");
}

/// Открывает указанный hidraw или vendor-интерфейс (iface 2) первого Flydigi V1.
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

/// Имена нажатых кнопок из флагов DeviceState.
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

/// Декодирование имён кнопок по сырым байтам (карта SDL, подтверждена).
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
    add(b[2], 0x80, "Y");
    add(b[3], 0x01, "X");
    add(b[3], 0x02, "Start");
    add(b[3], 0x04, "LB");
    add(b[3], 0x08, "RB");
    add(b[3], 0x10, "LT");
    add(b[3], 0x20, "RT");
    add(b[3], 0x40, "LS");
    add(b[3], 0x80, "RS");
    v
}

fn hat_name(n: u8) -> &'static str {
    match n {
        1 => "Up",
        2 => "Right",
        4 => "Down",
        8 => "Left",
        3 => "UpRight",
        6 => "DownRight",
        12 => "DownLeft",
        9 => "UpLeft",
        _ => "Center",
    }
}
