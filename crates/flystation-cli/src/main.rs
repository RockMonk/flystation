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
    /// Разрешить прямой доступ к hidraw при работающем демоне
    /// (конфликтует с сессией демона; только для отладки).
    #[arg(long, global = true)]
    force_direct: bool,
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
    /// Управление подсветкой устройства (LED-конфиг V1)
    Led {
        #[command(subcommand)]
        action: LedCommand,
    },
    /// Кривые стиков и триггеров устройства (основной конфиг V1)
    StickCurve {
        #[command(subcommand)]
        action: StickCurveCommand,
    },
    /// Показать логи
    Logs,
    /// Настройки gyro/mouse активного профиля
    Settings {
        #[command(subcommand)]
        action: SettingsCommand,
    },
    /// Конфигурация устройства (Фаза 5, config-блобы V1)
    DeviceConfig {
        #[command(subcommand)]
        action: DeviceConfigCommand,
    },
}

#[derive(Debug, Subcommand)]
enum SettingsCommand {
    /// Показать текущие настройки gyro, stick→mouse и mouse→stick
    Show,
    /// Изменить настройки (неуказанные параметры остаются как есть)
    Set {
        /// Gyro: включить или выключить (true/false)
        #[arg(long)]
        gyro_enabled: Option<bool>,
        /// Gyro: чувствительность по X, counts/°
        #[arg(long)]
        gyro_sensitivity_x: Option<f32>,
        /// Gyro: чувствительность по Y, counts/°
        #[arg(long)]
        gyro_sensitivity_y: Option<f32>,
        /// Gyro: мёртвая зона, °/с
        #[arg(long)]
        gyro_deadzone_dps: Option<f32>,
        /// Gyro: сглаживание 0.0..=0.95
        #[arg(long)]
        gyro_smoothing: Option<f32>,
        /// Gyro: инверсия X (true/false)
        #[arg(long)]
        gyro_invert_x: Option<bool>,
        /// Gyro: инверсия Y (true/false)
        #[arg(long)]
        gyro_invert_y: Option<bool>,
        /// Gyro: инверсия Z, крен/roll (true/false)
        #[arg(long)]
        gyro_invert_z: Option<bool>,
        /// Stick→mouse: включить или выключить (true/false)
        #[arg(long)]
        stick_mouse_enabled: Option<bool>,
        /// Stick→mouse: чувствительность по X, counts/сек
        #[arg(long)]
        stick_mouse_sensitivity_x: Option<f32>,
        /// Stick→mouse: чувствительность по Y, counts/сек
        #[arg(long)]
        stick_mouse_sensitivity_y: Option<f32>,
        /// Stick→mouse: мёртвая зона 0.0..=0.9
        #[arg(long)]
        stick_mouse_deadzone: Option<f32>,
        /// Stick→mouse: инверсия X (true/false)
        #[arg(long)]
        stick_mouse_invert_x: Option<bool>,
        /// Stick→mouse: инверсия Y (true/false)
        #[arg(long)]
        stick_mouse_invert_y: Option<bool>,
        /// Mouse→stick: включить или выключить (true/false)
        #[arg(long)]
        mouse_stick_enabled: Option<bool>,
        /// Mouse→stick: чувствительность, доля отклонения на count
        #[arg(long)]
        mouse_stick_sensitivity: Option<f32>,
        /// Mouse→stick: время возврата к центру, мс
        #[arg(long)]
        mouse_stick_decay_ms: Option<u64>,
        /// Mouse→stick: инверсия X (true/false)
        #[arg(long)]
        mouse_stick_invert_x: Option<bool>,
        /// Mouse→stick: инверсия Y (true/false)
        #[arg(long)]
        mouse_stick_invert_y: Option<bool>,
    },
    /// Сбросить настройки к проверенным значениям Vader 4 Pro
    ResetVader4Pro,
}

#[derive(Debug, Subcommand)]
enum LedCommand {
    /// Показать текущий LED-конфиг (только чтение)
    Show {
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
    },
    /// Все LED одним цветом (steady), запись с бэкапом и read-back
    Steady {
        /// Цвет RRGGBB или #RRGGBB
        color: String,
        /// Яркость 0..=100 (по умолчанию — текущая из конфига)
        #[arg(long)]
        brightness: Option<u8>,
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
        /// Куда сохранить бэкап текущего LED-конфига перед записью
        #[arg(long)]
        backup: Option<PathBuf>,
    },
    /// Эффект streamlined, запись с бэкапом и read-back
    Streamlined {
        /// Скорость эффекта 0..=100
        #[arg(long, default_value_t = 50)]
        speed: u8,
        /// Яркость 0..=100 (по умолчанию — текущая из конфига)
        #[arg(long)]
        brightness: Option<u8>,
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
        /// Куда сохранить бэкап текущего LED-конфига перед записью
        #[arg(long)]
        backup: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum StickCurveCommand {
    /// Показать все кривые стиков и триггеров (только чтение)
    Show {
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
    },
    /// Установить кривую (неуказанные поля остаются как есть), запись с бэкапом и read-back
    Set {
        /// Кривая: left, right, trigger-left или trigger-right
        target: String,
        /// Тип кривой
        #[arg(long = "type")]
        curve_type: Option<u8>,
        /// Мёртвая зона (zero)
        #[arg(long)]
        zero: Option<u8>,
        /// Точка 0, X
        #[arg(long)]
        point0_x: Option<u8>,
        /// Точка 0, Y
        #[arg(long)]
        point0_y: Option<u8>,
        /// Точка 1, X
        #[arg(long)]
        point1_x: Option<u8>,
        /// Точка 1, Y
        #[arg(long)]
        point1_y: Option<u8>,
        /// Конечная точка (end)
        #[arg(long)]
        end: Option<u8>,
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
        /// Куда сохранить бэкап текущего конфига перед записью
        #[arg(long)]
        backup: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum DeviceConfigCommand {
    /// Прочитать основной config-блоб и показать разбор (только чтение)
    Show {
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
    },
    /// Прочитать основной config-блоб и сохранить сырые байты в файл (бэкап)
    Dump {
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Файл для сырого блоба (520 байт)
        file: PathBuf,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
    },
    /// Снять полный бэкап: основной блоб — в файл, LED-блоб — в файл .led.bin рядом
    Backup {
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Файл для сырого блоба (520 байт)
        file: PathBuf,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
    },
    /// Восстановить config-блоб из файла: бэкап текущего, запись, read-back, откат при несовпадении
    Restore {
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Файл с сырым блобом (520 байт; с --led — LED-блоб)
        file: PathBuf,
        /// Куда сохранить бэкап текущего конфига перед записью
        #[arg(long)]
        backup: Option<PathBuf>,
        /// Восстанавливать LED-блоб вместо основного конфига
        #[arg(long)]
        led: bool,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
    },
    /// Прочитать LED-конфиг и показать разбор (только чтение)
    LedShow {
        /// ID конфигурации устройства
        #[arg(long, default_value_t = 0)]
        config_id: u8,
        /// Путь к HID-устройству (по умолчанию — первое найденное)
        #[arg(long)]
        path: Option<String>,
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
            match try_ipc_rumble(left, right, lt, rt, secs) {
                Ok(true) => {
                    println!(
                        "вибрация {secs}с через демон (left={left} right={right} lt={lt} rt={rt})"
                    );
                    std::thread::sleep(Duration::from_secs(secs));
                }
                Ok(false) => {
                    let dev = open_device(None)?;
                    dev.write(&flydigi_proto::v1::rumble_packet(left, right, lt, rt))?;
                    println!(
                        "вибрация {secs}с напрямую (left={left} right={right} lt={lt} rt={rt})"
                    );
                    std::thread::sleep(Duration::from_secs(secs));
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
                    let profiles = resp.profile_summaries.unwrap_or_default();
                    if profiles.is_empty() {
                        println!("профили не найдены (~/.config/flystation/profiles)");
                    }
                    for p in profiles {
                        println!("{} ({})", p.stem, p.device);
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
        Command::Settings { action } => match action {
            SettingsCommand::Show => match fetch_motion_settings() {
                Ok(settings) => print_motion_settings(&settings),
                Err(e) => println!("{e}"),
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
                        Err(e) => println!("{e}"),
                    }
                }
                Err(e) => println!("{e}"),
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
                stick_mouse_enabled,
                stick_mouse_sensitivity_x,
                stick_mouse_sensitivity_y,
                stick_mouse_deadzone,
                stick_mouse_invert_x,
                stick_mouse_invert_y,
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
                    if let Some(v) = stick_mouse_enabled {
                        settings.stick_to_mouse.enabled = v;
                    }
                    if let Some(v) = stick_mouse_sensitivity_x {
                        settings.stick_to_mouse.sensitivity_x = v;
                    }
                    if let Some(v) = stick_mouse_sensitivity_y {
                        settings.stick_to_mouse.sensitivity_y = v;
                    }
                    if let Some(v) = stick_mouse_deadzone {
                        settings.stick_to_mouse.deadzone = v;
                    }
                    if let Some(v) = stick_mouse_invert_x {
                        settings.stick_to_mouse.invert_x = v;
                    }
                    if let Some(v) = stick_mouse_invert_y {
                        settings.stick_to_mouse.invert_y = v;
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
                        Err(e) => println!("{e}"),
                    }
                }
                Err(e) => println!("{e}"),
            },
        },
        Command::DeviceConfig { action } => {
            guard_direct_hid(cli.force_direct)?;
            match action {
                DeviceConfigCommand::Show { config_id, path } => {
                    match read_device_blob(path, false, config_id) {
                        Ok(blob) => {
                            println!("прочитано байт: {}", blob.len());
                            match flydigi_proto::config::parse_config(&blob) {
                                Ok(cfg) => {
                                    println!("{cfg:#?}");
                                    let back = flydigi_proto::config::serialize_config(&cfg);
                                    println!(
                                        "roundtrip: {}",
                                        if back == blob {
                                            "OK (бит-в-бит)"
                                        } else {
                                            "НЕ СОВПАДАЕТ"
                                        }
                                    );
                                }
                                Err(e) => println!("разбор не удался: {e}"),
                            }
                        }
                        Err(e) => println!("{e}"),
                    }
                }
                DeviceConfigCommand::Dump {
                    config_id,
                    file,
                    path,
                } => match read_device_blob(path, false, config_id) {
                    Ok(blob) => match std::fs::write(&file, &blob) {
                        Ok(()) => {
                            println!("блоб сохранён: {} ({} байт)", file.display(), blob.len())
                        }
                        Err(e) => println!("не удалось записать файл: {e}"),
                    },
                    Err(e) => println!("{e}"),
                },
                DeviceConfigCommand::Backup {
                    config_id,
                    file,
                    path,
                } => match read_device_blob(path.clone(), false, config_id) {
                    Ok(blob) => match std::fs::write(&file, &blob) {
                        Ok(()) => {
                            println!("бэкап конфига: {} ({} байт)", file.display(), blob.len());
                            let mut led_file = file.clone();
                            led_file.set_extension("led.bin");
                            match read_device_blob(path, true, config_id) {
                                Ok(led_blob) => match std::fs::write(&led_file, &led_blob) {
                                    Ok(()) => println!(
                                        "бэкап LED: {} ({} байт)",
                                        led_file.display(),
                                        led_blob.len()
                                    ),
                                    Err(e) => println!("не удалось записать LED-бэкап: {e}"),
                                },
                                Err(e) => println!("LED-бэкап не сделан: {e}"),
                            }
                        }
                        Err(e) => println!("не удалось записать файл: {e}"),
                    },
                    Err(e) => println!("{e}"),
                },
                DeviceConfigCommand::Restore {
                    config_id,
                    file,
                    path,
                    backup,
                    led,
                } => match std::fs::read(&file) {
                    Ok(new_blob) => {
                        let valid: Result<(), String> = if led {
                            flydigi_proto::config::parse_led_config(&new_blob).map(|_| ())
                        } else {
                            flydigi_proto::config::parse_config(&new_blob).map(|_| ())
                        };
                        if let Err(e) = valid {
                            println!(
                                "файл не похож на {}-блоб: {e}",
                                if led { "LED" } else { "config" }
                            );
                        } else {
                            match open_device(path) {
                                Ok(dev) => {
                                    let backup_file = backup.unwrap_or_else(|| {
                                        PathBuf::from(if led {
                                            "flystation-led-backup.bin"
                                        } else {
                                            "flystation-config-backup.bin"
                                        })
                                    });
                                    match apply_blob_safely(
                                        &dev,
                                        &new_blob,
                                        led,
                                        config_id,
                                        Some(&backup_file),
                                    ) {
                                        Ok(_) => println!(
                                            "{} восстановлен из {} и подтверждён read-back",
                                            if led {
                                                "LED-конфиг"
                                            } else {
                                                "конфиг"
                                            },
                                            file.display()
                                        ),
                                        Err(e) => println!("{e}"),
                                    }
                                }
                                Err(e) => println!("{e}"),
                            }
                        }
                    }
                    Err(e) => println!("не удалось прочитать файл: {e}"),
                },
                DeviceConfigCommand::LedShow { config_id, path } => {
                    match read_device_blob(path, true, config_id) {
                        Ok(blob) => {
                            println!("прочитано байт: {}", blob.len());
                            match flydigi_proto::config::parse_led_config(&blob) {
                                Ok(cfg) => println!("{cfg:#?}"),
                                Err(e) => println!("разбор не удался: {e}"),
                            }
                        }
                        Err(e) => println!("{e}"),
                    }
                }
            }
        }
        Command::Led { action } => {
            guard_direct_hid(cli.force_direct)?;
            match action {
                LedCommand::Show { config_id, path } => {
                    match read_device_blob(path, true, config_id) {
                        Ok(blob) => {
                            println!("прочитано байт: {}", blob.len());
                            match flydigi_proto::config::parse_led_config(&blob) {
                                Ok(cfg) => println!("{cfg:#?}"),
                                Err(e) => println!("разбор не удался: {e}"),
                            }
                        }
                        Err(e) => println!("{e}"),
                    }
                }
                LedCommand::Steady {
                    color,
                    brightness,
                    config_id,
                    path,
                    backup,
                } => match parse_hex_color(&color) {
                    Ok(rgb) => match open_device(path) {
                        Ok(dev) => match read_blob_from(&dev, true, config_id) {
                            Ok(blob) => match flydigi_proto::config::parse_led_config(&blob) {
                                Ok(mut cfg) => {
                                    let brightness = brightness.unwrap_or(cfg.light_scale);
                                    if brightness > 100 {
                                        println!("яркость вне диапазона 0..=100");
                                    } else {
                                        cfg.set_steady(rgb, brightness);
                                        let new_blob =
                                            flydigi_proto::config::serialize_led_write_blob(&cfg);
                                        let backup_file = backup.unwrap_or_else(|| {
                                            PathBuf::from("flystation-led-backup.bin")
                                        });
                                        match apply_blob_safely(
                                        &dev,
                                        &new_blob,
                                        true,
                                        config_id,
                                        Some(&backup_file),
                                    ) {
                                        Ok(_) => println!(
                                            "LED steady #{:02X}{:02X}{:02X} применён и подтверждён read-back",
                                            rgb[0], rgb[1], rgb[2]
                                        ),
                                        Err(e) => println!("{e}"),
                                    }
                                    }
                                }
                                Err(e) => println!("разбор LED-конфига не удался: {e}"),
                            },
                            Err(e) => println!("{e}"),
                        },
                        Err(e) => println!("{e}"),
                    },
                    Err(e) => println!("{e}"),
                },
                LedCommand::Streamlined {
                    speed,
                    brightness,
                    config_id,
                    path,
                    backup,
                } => {
                    if speed > 100 {
                        println!("скорость вне диапазона 0..=100");
                    } else {
                        match open_device(path) {
                            Ok(dev) => match read_blob_from(&dev, true, config_id) {
                                Ok(blob) => match flydigi_proto::config::parse_led_config(&blob) {
                                    Ok(mut cfg) => {
                                        let brightness = brightness.unwrap_or(cfg.light_scale);
                                        if brightness > 100 {
                                            println!("яркость вне диапазона 0..=100");
                                        } else {
                                            cfg.set_streamlined(speed, brightness);
                                            let new_blob =
                                                flydigi_proto::config::serialize_led_write_blob(
                                                    &cfg,
                                                );
                                            let backup_file = backup.unwrap_or_else(|| {
                                                PathBuf::from("flystation-led-backup.bin")
                                            });
                                            match apply_blob_safely(
                                            &dev,
                                            &new_blob,
                                            true,
                                            config_id,
                                            Some(&backup_file),
                                        ) {
                                            Ok(_) => println!(
                                                "LED streamlined speed={speed} применён и подтверждён read-back"
                                            ),
                                            Err(e) => println!("{e}"),
                                        }
                                        }
                                    }
                                    Err(e) => println!("разбор LED-конфига не удался: {e}"),
                                },
                                Err(e) => println!("{e}"),
                            },
                            Err(e) => println!("{e}"),
                        }
                    }
                }
            }
        }
        Command::StickCurve { action } => {
            guard_direct_hid(cli.force_direct)?;
            match action {
                StickCurveCommand::Show { config_id, path } => {
                    match read_device_blob(path, false, config_id) {
                        Ok(blob) => match flydigi_proto::config::parse_config(&blob) {
                            Ok(cfg) => {
                                for (name, c) in [
                                    ("left", cfg.left_curve),
                                    ("right", cfg.right_curve),
                                    ("trigger-left", cfg.left_trigger_curve),
                                    ("trigger-right", cfg.right_trigger_curve),
                                ] {
                                    println!(
                                        "{name}: type={} zero={} p0=({},{}) p1=({},{}) end={}",
                                        c.curve_type,
                                        c.zero,
                                        c.point0_x,
                                        c.point0_y,
                                        c.point1_x,
                                        c.point1_y,
                                        c.end
                                    );
                                }
                            }
                            Err(e) => println!("разбор не удался: {e}"),
                        },
                        Err(e) => println!("{e}"),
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
                        println!("неизвестная кривая: {target} (left, right, trigger-left, trigger-right)");
                    } else {
                        match open_device(path) {
                            Ok(dev) => match read_blob_from(&dev, false, config_id) {
                                Ok(blob) => match flydigi_proto::config::parse_config(&blob) {
                                    Ok(mut cfg) => {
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
                                        let new_blob =
                                            flydigi_proto::config::serialize_config(&cfg);
                                        let backup_file = backup.unwrap_or_else(|| {
                                            PathBuf::from("flystation-config-backup.bin")
                                        });
                                        match apply_blob_safely(&dev, &new_blob, false, config_id, Some(&backup_file)) {
                                        Ok(_) => println!("кривая {target} применена и подтверждена read-back"),
                                        Err(e) => println!("{e}"),
                                    }
                                    }
                                    Err(e) => println!("разбор конфига не удался: {e}"),
                                },
                                Err(e) => println!("{e}"),
                            },
                            Err(e) => println!("{e}"),
                        }
                    }
                }
            }
        }
        cmd => tracing::info!(?cmd, "команда ещё не реализована (каркас)"),
    }
    Ok(())
}

/// Прямой доступ к hidraw конфликтует с сессией демона (второй владелец
/// HID; устройство игнорирует команды во время чужого трафика — сбои
/// чтения конфига зафиксированы в FIXES.txt). Команды, открывающие
/// vendor-интерфейс, при работающем демоне отказывают, кроме --force-direct.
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

/// Текущие настройки gyro/mouse активного профиля через IPC.
fn fetch_motion_settings() -> anyhow::Result<flystation_ipc::MotionSettings> {
    match flystation_ipc::request(&Request::GetMotionSettings, Duration::from_secs(2)) {
        Ok(resp) if resp.ok => resp
            .motion_settings
            .ok_or_else(|| anyhow::anyhow!("демон не вернул настройки")),
        Ok(resp) => anyhow::bail!("демон отклонил запрос: {}", resp.error.unwrap_or_default()),
        Err(e) => anyhow::bail!("демон недоступен ({e}); запустите flystationd"),
    }
}

/// Отправить настройки демону: он валидирует, сохраняет TOML и применяет на лету.
fn send_motion_settings(
    settings: flystation_ipc::MotionSettings,
) -> anyhow::Result<flystation_ipc::MotionSettings> {
    match flystation_ipc::request(
        &Request::SetMotionSettings { settings },
        Duration::from_secs(2),
    ) {
        Ok(resp) if resp.ok => Ok(resp
            .motion_settings
            .unwrap_or_else(|| panic!("демон не вернул применённые настройки"))),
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
    let s = &settings.stick_to_mouse;
    println!(
        "[stick_to_mouse] enabled={} source={:?} sensitivity_x={} sensitivity_y={} deadzone={} invert_x={} invert_y={}",
        s.enabled, s.source, s.sensitivity_x, s.sensitivity_y, s.deadzone, s.invert_x, s.invert_y
    );
    let m = &settings.mouse_to_stick;
    println!(
        "[mouse_to_stick] enabled={} target={:?} sensitivity={} decay_ms={} invert_x={} invert_y={}",
        m.enabled, m.target, m.sensitivity, m.decay_ms, m.invert_x, m.invert_y
    );
}

/// Прочитать config-блоб устройства напрямую по HID (команды 235/229):
/// запрос, затем сбор пакетов `ConfigReader` до таймаута 5 секунд.
/// Только чтение — записи в устройство здесь нет.
fn read_device_blob(path: Option<String>, led: bool, config_id: u8) -> anyhow::Result<Vec<u8>> {
    let dev = open_device(path)?;
    read_blob_from(&dev, led, config_id)
}

/// Чтение блоба с уже открытого устройства (команды 235/229).
/// Устройство игнорирует запрос, пришедший сразу после предыдущей
/// передачи: на железе LED после основного конфига дал 0 пакетов без
/// паузы и все 49 после 0,2 с. Поэтому при неудаче — пауза 300 мс
/// и повтор запроса, до 3 попыток.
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

/// Запись блоба пакетами 234/231: каждый пакет ждёт ACK до 3 с,
/// повторы и обе схемы нумерации ACK — в `ConfigWriteSession`.
fn write_blob_to(
    dev: &hidapi::HidDevice,
    data: &[u8],
    config_id: u8,
    led: bool,
) -> anyhow::Result<()> {
    use flydigi_proto::config::{write_ack, ConfigWriteSession};
    let mut session = ConfigWriteSession::new(data, config_id, led);
    let mut buf = [0u8; 64];
    while !session.is_finished() {
        let packet = *session
            .next_packet()
            .expect("пакет есть, пока сессия не завершена");
        dev.write(&packet)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut acked = false;
        while Instant::now() < deadline {
            let n = dev.read_timeout(&mut buf, 200)?;
            if n == 0 {
                continue;
            }
            if let Some(ack) = write_ack(&buf[..n], led) {
                if session.on_ack(ack) {
                    acked = true;
                    break;
                }
            }
        }
        if !acked && !session.on_timeout() {
            anyhow::bail!(
                "устройство не подтвердило пакет {} из {} (ACK не пришёл, повторы исчерпаны)",
                session.index() + 1,
                session.parcel_count()
            );
        }
    }
    Ok(())
}

/// Сравнение записанного блоба с read-back: длины могут отличаться
/// (LED читается на 490 байт, пишется 470–500), поэтому общий префикс
/// обязан совпасть, а хвосты за его пределами — быть нулевыми.
fn blobs_match(written: &[u8], readback: &[u8]) -> bool {
    let n = written.len().min(readback.len());
    written[..n] == readback[..n]
        && written[n..].iter().all(|b| *b == 0)
        && readback[n..].iter().all(|b| *b == 0)
}

/// Safety-модель записи (Фаза 5 p5-2): прочитать текущий блоб и сохранить
/// его в backup-файл (если задан), записать новый, перечитать и сравнить;
/// при несовпадении — откат записью бэкапа и ошибка. Возвращает бэкап.
fn apply_blob_safely(
    dev: &hidapi::HidDevice,
    new_blob: &[u8],
    led: bool,
    config_id: u8,
    backup_file: Option<&std::path::Path>,
) -> anyhow::Result<Vec<u8>> {
    let backup = read_blob_from(dev, led, config_id)?;
    if let Some(file) = backup_file {
        std::fs::write(file, &backup)?;
        println!("бэкап сохранён: {} ({} байт)", file.display(), backup.len());
    }
    tracing::info!(
        led,
        config_id,
        bytes = new_blob.len(),
        "запись конфига устройства"
    );
    write_blob_to(dev, new_blob, config_id, led)?;
    let readback = read_blob_from(dev, led, config_id)?;
    if blobs_match(new_blob, &readback) {
        return Ok(backup);
    }
    tracing::warn!("read-back не совпал с записанным блобом, откат к бэкапу");
    write_blob_to(dev, &backup, config_id, led)?;
    anyhow::bail!("read-back не совпал с записанным блобом; выполнен откат к бэкапу")
}

/// Разбор цвета RRGGBB или #RRGGBB для команды led.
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

/// Rumble через демона. Ok(true) — выполнено через IPC; Ok(false) —
/// демон не запущен, можно напрямую; Err — демон запущен, но отказал:
/// напрямую нельзя, второй владелец hidraw конфликтует с сессией.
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
            tracing::debug!(error = %e, "IPC недоступен, rumble напрямую");
            Ok(false)
        }
    }
}

/// Запрашивает device info (0xEC) и печатает ответ.
/// Через IPC к демону; напрямую по hidraw — только когда демон НЕ
/// запущен (при работающем демоне второй владелец HID конфликтует
/// с сессией, а ответ 0xEC уже ловит основной цикл демона).
fn query_device_info() {
    match flystation_ipc::request(&Request::DeviceInfo, Duration::from_secs(2)) {
        Ok(resp) if resp.ok => {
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
            }
            return;
        }
        Ok(resp) => {
            println!(
                "демон: {}",
                resp.error
                    .unwrap_or_else(|| "device info недоступна".into())
            );
            return;
        }
        Err(e) => {
            tracing::debug!(error = %e, "IPC недоступен, device info напрямую");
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
