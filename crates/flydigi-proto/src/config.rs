//! Config-блобы устройства V1 (Фаза 5), формат — по flydigictl
//! (`pkg/flydigi/config` + `pkg/flydigi/protocol/dinput`).
//!
//! Транспорт: чтение — команда 235 (основной конфиг, 52 пакета) или 229
//! (LED, 49 пакетов); каждый ответный репорт несёт индекс пакета в байте 3,
//! 10 байт данных в байтах 5..15 и эхо команды в байте 15. Запись — команды
//! 234/231, пакеты по 14 байт, ACK — репорт с тем же эхо и номером пакета
//! в байте 3. Чистая логика без I/O: транспорт живёт в CLI/демоне.

use crate::v1::{CMD_READ_CONFIG, CMD_READ_LED_CONFIG, CMD_WRITE_CONFIG, CMD_WRITE_LED_CONFIG};

pub const PARCEL_LEN: usize = 10;
pub const PACKET_LEN: usize = 14;
pub const CONFIG_PACKETS: usize = 52;
pub const LED_PACKETS: usize = 49;
pub const CONFIG_BLOB_LEN: usize = CONFIG_PACKETS * PARCEL_LEN;
pub const LED_BLOB_LEN: usize = LED_PACKETS * PARCEL_LEN;
const INNER_CONFIG: u8 = 34;
const INNER_LED: u8 = 51;
const PARCEL_MARKER: u8 = 160;

/// Запрос чтения конфига: 12 байт `[05, cmd, config_id, 0…]`.
pub fn read_config_request(led: bool, config_id: u8) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[0] = 0x05;
    p[1] = if led {
        CMD_READ_LED_CONFIG
    } else {
        CMD_READ_CONFIG
    };
    p[2] = config_id;
    p
}

/// Репорт — пакет ответа на чтение конфига/LED с ожидаемым эхо команды.
pub fn is_config_packet(report: &[u8], led: bool) -> bool {
    let cmd = if led {
        CMD_READ_LED_CONFIG
    } else {
        CMD_READ_CONFIG
    };
    report.len() >= 16 && report[0] == 0x04 && report[1] != 0xFE && report[15] == cmd
}

/// Репорт — ACK пакета записи (эхо 234/231, номер пакета в байте 3).
pub fn write_ack(report: &[u8], led: bool) -> Option<u8> {
    let cmd = if led {
        CMD_WRITE_LED_CONFIG
    } else {
        CMD_WRITE_CONFIG
    };
    if report.len() >= 16 && report[0] == 0x04 && report[1] != 0xFE && report[15] == cmd {
        Some(report[3])
    } else {
        None
    }
}

/// Итог скармливания одного репорта `ConfigReader::feed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedOutcome {
    /// Валидный пакет принят (в том числе не по порядку).
    Accepted,
    /// Повтор уже принятого пакета — игнорируется без сброса состояния.
    Duplicate,
    /// Пакет не из этой передачи (эхо/маркер), состояние не тронуто.
    Invalid,
}

/// Аккумулятор пакетов чтения: пакеты складываются по индексу в любом
/// порядке, чтение завершено, когда получены все. Живой Vader 2
/// (DeviceType 20, донгл 2.4G) теряет ~15% пакетов передачи 235 в
/// каждой попытке (команда 235, эхо в байте 15) — строго последовательный
/// приём, как в `internal.ConfigReader` flydigictl, на нём не собирается
/// никогда (нужны все 52 пакета подряд без единого пропуска); вызывающий
/// при таймауте повторяет запрос и ДОСЫЛАЕТ недостающее в тот же ридер
/// (см. ретраи в `DeviceOpRunner`), поэтому между попытками аккумулятор
/// не сбрасывается.
#[derive(Debug, Clone)]
pub struct ConfigReader {
    total: usize,
    received: usize,
    got: Vec<bool>,
    buf: Vec<u8>,
}

impl ConfigReader {
    pub fn new(led: bool) -> Self {
        let total = if led { LED_PACKETS } else { CONFIG_PACKETS };
        Self {
            total,
            received: 0,
            got: vec![false; total],
            buf: vec![0; total * PARCEL_LEN],
        }
    }
    pub fn reset(&mut self) {
        self.received = 0;
        self.got.iter_mut().for_each(|g| *g = false);
        self.buf.iter_mut().for_each(|b| *b = 0);
    }
    /// Скормить репорт; итог — [`FeedOutcome`]. Пакет с новым индексом
    /// принимается независимо от порядка; повтор — `Duplicate`.
    pub fn feed(&mut self, report: &[u8], led: bool) -> FeedOutcome {
        if !is_config_packet(report, led) {
            return FeedOutcome::Invalid;
        }
        let idx = report[3] as usize;
        if idx >= self.total || self.got[idx] {
            return if idx < self.total {
                FeedOutcome::Duplicate
            } else {
                FeedOutcome::Invalid
            };
        }
        let start = idx * PARCEL_LEN;
        self.buf[start..start + PARCEL_LEN].copy_from_slice(&report[5..15]);
        self.got[idx] = true;
        self.received += 1;
        FeedOutcome::Accepted
    }
    /// Сколько уникальных пакетов принято (прогресс между попытками
    /// чтения у вызывающего: пакеты дособираются с разных передач).
    pub fn received(&self) -> usize {
        self.received
    }
    pub fn is_finished(&self) -> bool {
        self.received == self.total
    }
    pub fn data(&self) -> Option<&[u8]> {
        self.is_finished().then_some(&self.buf[..])
    }
}

/// Пакеты записи по `parcels.go`: заголовок `[05, 234, nPkts, 160, cfgId]`
/// (LED: `[05, 231, cfgId, nPkts]`), далее пакеты
/// `[05, inner, data×10, 160, idx]`, inner = 34 (конфиг) / 51 (LED).
pub fn build_write_parcels(
    data: &[u8],
    config_id: u8,
    led: bool,
) -> Result<Vec<[u8; PACKET_LEN]>, String> {
    let parcel_count = data.len().div_ceil(PARCEL_LEN);
    // Аудит 2026-12-10: счётчик пакетов в заголовке и индексы — u8;
    // раньше >255 пакетов молча truncat'ились в заголовке.
    if parcel_count > u8::MAX as usize {
        return Err(format!(
            "данные слишком большие для протокола записи: {parcel_count} пакетов > 255"
        ));
    }
    let mut out = Vec::with_capacity(parcel_count + 1);
    let mut header = [0u8; PACKET_LEN];
    header[0] = 0x05;
    if led {
        header[1] = CMD_WRITE_LED_CONFIG;
        header[2] = config_id;
        header[3] = parcel_count as u8;
    } else {
        header[1] = CMD_WRITE_CONFIG;
        header[2] = parcel_count as u8;
        header[3] = PARCEL_MARKER;
        header[4] = config_id;
    }
    out.push(header);
    let inner = if led { INNER_LED } else { INNER_CONFIG };
    for i in 0..parcel_count {
        let mut p = [0u8; PACKET_LEN];
        p[0] = 0x05;
        p[1] = inner;
        for j in 0..PARCEL_LEN {
            let idx = i * PARCEL_LEN + j;
            if idx < data.len() {
                p[2 + j] = data[idx];
            }
        }
        p[12] = PARCEL_MARKER;
        p[13] = i as u8;
        out.push(p);
    }
    Ok(out)
}

/// Максимум отправок одного пакета записи (1 первая + 2 повтора),
/// как `maxRetries = 3` в `ConfigWriter.Send` flydigictl.
pub const WRITE_MAX_RETRIES: u8 = 3;

/// Сессия записи конфига: чистая логика без I/O (Фаза 5 p5-2).
///
/// Транспорт шлёт `next_packet()`, ждёт ACK и вызывает
/// `on_ack()` при репорте с `write_ack()`, `on_timeout()` при таймауте.
/// Устройство использует одну из двух схем нумерации ACK (flydigictl
/// ждёт `ack >= i` по номеру чанка; устройство может слать номер пакета
/// данных). Схема фиксируется по первому data-ACK сессии: смешанные
/// схемы в одной сессии не принимаются — дублирующийся ACK предыдущего
/// пакета раньше преждевременно подтверждал текущий (аудит 2026-12-10).
/// Устаревшие ACK игнорируются, повторы ограничены WRITE_MAX_RETRIES.
#[derive(Debug, Clone)]
pub struct ConfigWriteSession {
    parcels: Vec<[u8; PACKET_LEN]>,
    index: usize,
    attempts: u8,
    ack_scheme: Option<AckScheme>,
}

/// Схема нумерации data-ACK, зафиксированная сессией.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AckScheme {
    /// `ack == index` (номер пакета записи, заголовок — 0).
    Index,
    /// `ack + 1 == index` (номер чанка данных, первый чанк — 0).
    Chunk,
}

impl ConfigWriteSession {
    pub fn try_new(data: &[u8], config_id: u8, led: bool) -> Result<Self, String> {
        Ok(Self {
            parcels: build_write_parcels(data, config_id, led)?,
            index: 0,
            attempts: 0,
            ack_scheme: None,
        })
    }

    pub fn parcel_count(&self) -> usize {
        self.parcels.len()
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn attempts(&self) -> u8 {
        self.attempts
    }

    pub fn next_packet(&self) -> Option<&[u8; PACKET_LEN]> {
        self.parcels.get(self.index)
    }

    pub fn is_finished(&self) -> bool {
        self.index >= self.parcels.len()
    }

    /// Принять ACK; `true` — пакет подтверждён, сессия перешла к следующему.
    /// Заголовок подтверждается ACK 255 (проверено на железе: после
    /// заголовка 231 устройство шлёт `04 FF F0 FF … E7`) или ACK 0.
    /// Пакеты данных — по зафиксированной схеме (см. struct): первый
    /// data-ACK выбирает схему, дальше только она.
    pub fn on_ack(&mut self, ack: u8) -> bool {
        if self.is_finished() {
            return false;
        }
        let ack = ack as usize;
        if self.index == 0 {
            if ack == 0 || ack == 255 {
                self.index += 1;
                self.attempts = 0;
                return true;
            }
            return false;
        }
        let by_index = ack == self.index;
        let by_chunk = ack + 1 == self.index;
        let ok = match self.ack_scheme {
            Some(AckScheme::Index) => by_index,
            Some(AckScheme::Chunk) => by_chunk,
            None => by_index || by_chunk,
        };
        if !ok {
            return false;
        }
        if self.ack_scheme.is_none() {
            self.ack_scheme = Some(if by_index {
                AckScheme::Index
            } else {
                AckScheme::Chunk
            });
        }
        self.index += 1;
        self.attempts = 0;
        true
    }

    /// Таймаут ожидания ACK; `true` — повторить текущий пакет,
    /// `false` — ретраи исчерпаны, запись прервана.
    pub fn on_timeout(&mut self) -> bool {
        self.attempts = self.attempts.saturating_add(1);
        self.attempts < WRITE_MAX_RETRIES
    }

    /// Пропустить пакет, ACK на который так и не пришёл, и продолжить
    /// запись остальных. Нужно для LED: устройство применяет пакет, но
    /// иногда теряет все ACK; фактическое состояние всё равно проверяется
    /// read-back, а при несовпадении выполняется откат.
    pub fn skip_unacked(&mut self) {
        if !self.is_finished() {
            self.index += 1;
            self.attempts = 0;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Curve {
    pub curve_type: u8,
    pub zero: u8,
    pub point0_x: u8,
    pub point0_y: u8,
    pub point1_x: u8,
    pub point1_y: u8,
    pub end: u8,
}

impl Curve {
    fn parse(d: &[u8]) -> Self {
        Self {
            curve_type: d[0],
            zero: d[1],
            point0_x: d[2],
            point0_y: d[3],
            point1_x: d[4],
            point1_y: d[5],
            end: d[6],
        }
    }
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[
            self.curve_type,
            self.zero,
            self.point0_x,
            self.point0_y,
            self.point1_x,
            self.point1_y,
            self.end,
        ]);
    }
}

/// Одна клавиша KeyMapping: 3 байта (цель, turbo_type, turbo).
/// Цель 255 = без ремапа, 254 = не-геймпадное назначение (как в marshal.go).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyMappingEntry {
    pub target: u8,
    pub turbo_type: u8,
    pub turbo: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BasicLed {
    pub header: u8,
    pub mode: u8,
    pub period: u8,
    pub light: u8,
    pub color0: [u8; 3],
    pub color1: [u8; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MotorSide {
    pub motor_type: u8,
    pub min: u8,
    pub max: u8,
    pub scale: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MotorConfig {
    /// В wire-формате main_switch инвертирован: 0 = включён.
    pub main_switch: bool,
    pub left: MotorSide,
    pub right: MotorSide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TriggerMotorSet {
    pub set_type: u8,
    pub min: u8,
    pub max: u8,
    pub filter: u8,
    pub vibr_limit: u8,
    pub scale: u8,
    pub time_limit: u8,
}

impl TriggerMotorSet {
    fn parse(d: &[u8]) -> Self {
        Self {
            set_type: d[0],
            min: d[1],
            max: d[2],
            filter: d[3],
            vibr_limit: d[4],
            scale: d[5],
            time_limit: d[6],
        }
    }
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[
            self.set_type,
            self.min,
            self.max,
            self.filter,
            self.vibr_limit,
            self.scale,
            self.time_limit,
        ]);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AutoTrigger {
    pub mode: u8,
    pub bind_type: u8,
    pub min_filter: u8,
    pub scale: u8,
    pub trigger_params: [u8; 5],
    pub mixed_border: u8,
    pub mixed_params: [u8; 10],
}

impl AutoTrigger {
    fn parse(d: &[u8]) -> Self {
        let mut trigger_params = [0u8; 5];
        trigger_params.copy_from_slice(&d[4..9]);
        let mut mixed_params = [0u8; 10];
        mixed_params.copy_from_slice(&d[10..20]);
        Self {
            mode: d[0],
            bind_type: d[1],
            min_filter: d[2],
            scale: d[3],
            trigger_params,
            mixed_border: d[9],
            mixed_params,
        }
    }
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[self.mode, self.bind_type, self.min_filter, self.scale]);
        out.extend_from_slice(&self.trigger_params);
        out.push(self.mixed_border);
        out.extend_from_slice(&self.mixed_params);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MotionConfig {
    pub map_type: u8,
    pub open_key_id: u8,
    pub open_map_method: u8,
    pub zero: u8,
    pub sensitivity_x: u8,
    pub sensitivity_y: u8,
    pub mode: u8,
    pub open_key_ext_id: u8,
}

/// Основной config-блоб: секции фиксированных смещений `getConfigListsV2`
/// (0..230) плюс сырой хвост макросов — он сохраняется как есть, чтобы
/// roundtrip был побитовым и чужие макросы не терялись при записи.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceConfig {
    pub version: [u8; 2],
    /// Wire-байт длины пакета; в структуре — значение минус 1, как в flydigictl.
    pub package_length: u8,
    pub led: BasicLed,
    pub keys: Vec<KeyMappingEntry>,
    pub left_curve: Curve,
    pub right_curve: Curve,
    pub left_trigger_curve: Curve,
    pub right_trigger_curve: Curve,
    pub motion: MotionConfig,
    pub motor: MotorConfig,
    /// TriggerMotor: main_switch (инвертирован в wire) + 4 набора по 7 байт.
    pub trigger_motor_switch: bool,
    pub trigger_motor: [TriggerMotorSet; 4],
    pub lunpan: [u8; 2],
    pub auto_left: AutoTrigger,
    pub auto_right: AutoTrigger,
    /// Байты 225.. исходного блоба: заголовок макросов (5 байт 0xFF при записи
    /// из flydigictl) и сами макросы — roundtrip без изменений.
    pub macro_tail: Vec<u8>,
}

pub fn parse_config(data: &[u8]) -> Result<DeviceConfig, String> {
    if data.len() < 230 {
        return Err(format!(
            "config-блоб слишком короткий: {} < 230",
            data.len()
        ));
    }
    // Vader 3 Pro отдаёт версию 0.2, Vader 4 Pro — 1.3: major 0 и 1 оба
    // валидны, раскладка секций по смещениям совпадает (проверено на живом
    // блобе: кривые, мотор, motion — на своих местах). Default — 0.0/0.1.
    if data[0] > 1 || (data[0] == 0 && data[1] < 2) {
        return Err(format!(
            "неподдерживаемая версия конфига: {}.{}",
            data[0], data[1]
        ));
    }
    let led_d = &data[3..13];
    let mut keys = Vec::with_capacity(32);
    for i in 0..32 {
        let d = &data[13 + i * 3..13 + i * 3 + 3];
        keys.push(KeyMappingEntry {
            target: d[0],
            turbo_type: d[1],
            turbo: d[2],
        });
    }
    let motor_d = &data[145..154];
    let (lmin, lmax) = if motor_d[2] > motor_d[3] {
        (motor_d[3], motor_d[2])
    } else {
        (motor_d[2], motor_d[3])
    };
    let (rmin, rmax) = if motor_d[6] > motor_d[7] {
        (motor_d[7], motor_d[6])
    } else {
        (motor_d[6], motor_d[7])
    };
    let tm = &data[154..183];
    let mut trigger_motor = [TriggerMotorSet::default(); 4];
    for (i, set) in trigger_motor.iter_mut().enumerate() {
        *set = TriggerMotorSet::parse(&tm[1 + i * 7..1 + i * 7 + 7]);
    }
    let motion_d = &data[137..145];
    Ok(DeviceConfig {
        version: [data[0], data[1]],
        package_length: data[2].saturating_sub(1),
        led: BasicLed {
            header: led_d[0],
            mode: led_d[1],
            period: led_d[2],
            light: led_d[3],
            color0: [led_d[4], led_d[5], led_d[6]],
            color1: [led_d[7], led_d[8], led_d[9]],
        },
        keys,
        left_curve: Curve::parse(&data[109..116]),
        right_curve: Curve::parse(&data[116..123]),
        left_trigger_curve: Curve::parse(&data[123..130]),
        right_trigger_curve: Curve::parse(&data[130..137]),
        motion: MotionConfig {
            map_type: motion_d[0],
            open_key_id: motion_d[1],
            open_map_method: motion_d[2],
            zero: motion_d[3],
            sensitivity_x: motion_d[4],
            sensitivity_y: motion_d[5],
            mode: motion_d[6],
            open_key_ext_id: motion_d[7],
        },
        motor: MotorConfig {
            main_switch: motor_d[0] == 0,
            left: MotorSide {
                motor_type: motor_d[1],
                min: lmin,
                max: lmax,
                scale: motor_d[4],
            },
            right: MotorSide {
                motor_type: motor_d[5],
                min: rmin,
                max: rmax,
                scale: motor_d[8],
            },
        },
        trigger_motor_switch: tm[0] == 0,
        trigger_motor,
        lunpan: [data[183], data[184]],
        auto_left: AutoTrigger::parse(&data[185..205]),
        auto_right: AutoTrigger::parse(&data[205..225]),
        macro_tail: data[225..].to_vec(),
    })
}

/// Сериализация в порядке `ConvertByteByGConfig`; секции макросов берутся
/// из `macro_tail` как есть (первые 5 байт — разделитель 0xFF при исходной
/// записи flydigictl, последние 2 байта блоба — 0xFF 0xFF).
pub fn serialize_config(cfg: &DeviceConfig) -> Vec<u8> {
    let mut out = Vec::with_capacity(230 + cfg.macro_tail.len());
    out.extend_from_slice(&cfg.version);
    out.push(cfg.package_length + 1);
    out.extend_from_slice(&[32, cfg.led.mode, cfg.led.period, cfg.led.light]);
    out.extend_from_slice(&cfg.led.color0);
    out.extend_from_slice(&cfg.led.color1);
    for k in &cfg.keys {
        out.extend_from_slice(&[k.target, k.turbo_type, k.turbo]);
    }
    cfg.left_curve.write(&mut out);
    cfg.right_curve.write(&mut out);
    cfg.left_trigger_curve.write(&mut out);
    cfg.right_trigger_curve.write(&mut out);
    out.extend_from_slice(&[
        cfg.motion.map_type,
        cfg.motion.open_key_id,
        cfg.motion.open_map_method,
        cfg.motion.zero,
        cfg.motion.sensitivity_x,
        cfg.motion.sensitivity_y,
        cfg.motion.mode,
        cfg.motion.open_key_ext_id,
    ]);
    out.push(if cfg.motor.main_switch { 0 } else { 1 });
    out.extend_from_slice(&[
        cfg.motor.left.motor_type,
        cfg.motor.left.min,
        cfg.motor.left.max,
        cfg.motor.left.scale,
    ]);
    out.extend_from_slice(&[
        cfg.motor.right.motor_type,
        cfg.motor.right.min,
        cfg.motor.right.max,
        cfg.motor.right.scale,
    ]);
    out.push(if cfg.trigger_motor_switch { 0 } else { 1 });
    for set in &cfg.trigger_motor {
        set.write(&mut out);
    }
    out.extend_from_slice(&cfg.lunpan);
    cfg.auto_left.write(&mut out);
    cfg.auto_right.write(&mut out);
    out.extend_from_slice(&cfg.macro_tail);
    out
}

/// Motion-секция V1-конфига (7 байт, `MotionMappingBean` Space Station).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MotionConfigV1 {
    pub map_type: u8,
    pub open_key_id: u8,
    pub open_map_method: u8,
    pub zero: u8,
    pub sensitivity: u8,
    pub mode: u8,
    pub open_key_ext_id: u8,
}

/// Основной config-блоб поколения V1 (версия 0.1): Vader 2 (DeviceType
/// 20/21/23) и Vader 2 Pro (22). Раскладка — по живому дампу DeviceType 20
/// (2026-12-12: имя GBK, LED `20 00 1e 00 00 74 ff…`, дефолтные кривые
/// стиков `00 40 40 7f 7f`×2 легли ровно) и декомпилированному
/// Space Station 1.0.5.6 (`ApexSpace.ConfigUtils.getConfigByListByte`);
/// flydigictl этот формат отвергает как «can't parse config V1»:
///
/// ```text
/// 0..2    версия «0.1»
/// 2..14   имя профиля, 12 байт GBK (живой пад: «我的默认配置»)
/// 14..24  Basic LED (тот же 10-байтовый блок, что в V2)
/// 24..56  KeyMapping: 32 ключа × 1 байт (255 = без ремапа), НЕ тройки V2
/// 56..66  JoyMapping: (zero, p0x, p0y, p1x, p1y) × 2 стика
/// 66..76  резерв: официальный писатель дублирует туда JoyMapping,
///         парсер пропускает; roundtrip обязан сохранять как есть
/// 76..83  MotionMapping (7 байт, см. MotionConfigV1)
/// 83      Motor level
/// 84..86  Lunpan: type, rev
/// 86..    макросы (count + заголовок + шаги) — сохраняются как есть
/// ```
///
/// Отдельного LED-блоба (команда 229) у этого поколения нет: живой
/// Vader 2 на 229 молчит — подсветка живёт в Basic LED основного блоба.
/// Запись разрешена для Vader 2/2 Pro (`V1Model::config_writable` = true):
/// полный 520-байтный блоб с read-back подтверждён на железе LED-патчем
/// и патчем лимитов моторов (2026-12-13/14). Apex 4 / Vader 3 Pro — только
/// чтение (раскладка не проверена). Сериализатор используется LED-патчем
/// и roundtrip-проверкой; `macro_tail` (86..) сохраняется как есть, включая
/// структуру лимитов моторов на байтах 145..154 (см. FIXES 2026-12-13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceConfigV1 {
    pub version: [u8; 2],
    /// Сырые байты имени профиля (12, GBK, дополнены нулями).
    pub name_raw: [u8; 12],
    pub led: BasicLed,
    /// 32 ключа × 1 байт цели (255 = без ремапа).
    pub keys: [u8; 32],
    /// JoyMapping как на проводе: [zero, p0x, p0y, p1x, p1y] × 2 стика.
    pub joy: [u8; 10],
    /// Байты 66..76 — официальный парсер их пропускает, roundtrip хранит.
    pub reserved_66_76: [u8; 10],
    pub motion: MotionConfigV1,
    pub motor_level: u8,
    pub lunpan: [u8; 2],
    /// Байты 86.. исходного блоба (макросы) — сохраняются как есть.
    pub macro_tail: Vec<u8>,
}

/// Блоб поколения V1 (версия 0.1 и длина не меньше фиксированной части)?
pub fn is_v1_config(data: &[u8]) -> bool {
    data.len() >= 86 && data[0] == 0 && data[1] == 1
}

/// Имя профиля V1 из GBK-байт: хвостовые нули отрезаются, остальное
/// декодируется GBK (официальное имя по умолчанию — «我的默认配置»).
pub fn config_name_v1(name_raw: &[u8; 12]) -> String {
    let end = name_raw
        .iter()
        .rposition(|b| *b != 0)
        .map(|i| i + 1)
        .unwrap_or(0);
    let (s, _, _) = encoding_rs::GBK.decode(&name_raw[..end]);
    s.trim_end_matches('\0').to_string()
}

pub fn parse_config_v1(data: &[u8]) -> Result<DeviceConfigV1, String> {
    if data.len() < 86 {
        return Err(format!(
            "V1 config-блоб слишком короткий: {} < 86",
            data.len()
        ));
    }
    if !is_v1_config(data) {
        return Err(format!("не V1-конфиг: версия {}.{}", data[0], data[1]));
    }
    let mut name_raw = [0u8; 12];
    name_raw.copy_from_slice(&data[2..14]);
    let mut keys = [0u8; 32];
    keys.copy_from_slice(&data[24..56]);
    let mut joy = [0u8; 10];
    joy.copy_from_slice(&data[56..66]);
    let mut reserved_66_76 = [0u8; 10];
    reserved_66_76.copy_from_slice(&data[66..76]);
    let led_d = &data[14..24];
    Ok(DeviceConfigV1 {
        version: [data[0], data[1]],
        name_raw,
        led: BasicLed {
            header: led_d[0],
            mode: led_d[1],
            period: led_d[2],
            light: led_d[3],
            color0: [led_d[4], led_d[5], led_d[6]],
            color1: [led_d[7], led_d[8], led_d[9]],
        },
        keys,
        joy,
        reserved_66_76,
        motion: MotionConfigV1 {
            map_type: data[76],
            open_key_id: data[77],
            open_map_method: data[78],
            zero: data[79],
            sensitivity: data[80],
            mode: data[81],
            open_key_ext_id: data[82],
        },
        motor_level: data[83],
        lunpan: [data[84], data[85]],
        macro_tail: data[86..].to_vec(),
    })
}

/// Сериализация V1 в порядке официального `getDoubleListByConfig`;
/// заголовок LED берётся из структуры (не хардкодим 32), чтобы roundtrip
/// был побитовым на любом валидном входе.
pub fn serialize_config_v1(cfg: &DeviceConfigV1) -> Vec<u8> {
    let mut out = Vec::with_capacity(86 + cfg.macro_tail.len());
    out.extend_from_slice(&cfg.version);
    out.extend_from_slice(&cfg.name_raw);
    out.extend_from_slice(&[cfg.led.header, cfg.led.mode, cfg.led.period, cfg.led.light]);
    out.extend_from_slice(&cfg.led.color0);
    out.extend_from_slice(&cfg.led.color1);
    out.extend_from_slice(&cfg.keys);
    out.extend_from_slice(&cfg.joy);
    out.extend_from_slice(&cfg.reserved_66_76);
    out.extend_from_slice(&[
        cfg.motion.map_type,
        cfg.motion.open_key_id,
        cfg.motion.open_map_method,
        cfg.motion.zero,
        cfg.motion.sensitivity,
        cfg.motion.mode,
        cfg.motion.open_key_ext_id,
    ]);
    out.push(cfg.motor_level);
    out.extend_from_slice(&cfg.lunpan);
    out.extend_from_slice(&cfg.macro_tail);
    out
}

/// LED-конфиг (`NewLedConfigBean`): заголовок 20 байт + группы RGB.
/// flydigictl читает 15 групп по 10 юнитов — данных на 16 групп не хватает.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedConfig {
    pub version: [u8; 2],
    pub config_type: u8,
    pub loop_start: u8,
    pub loop_end: u8,
    pub loop_time: u8,
    pub light_scale: u8,
    pub rgb_num: u8,
    pub mode: u8,
    pub reserve: [u8; 11],
    /// RGB-тройки: группа × юнит × [R, G, B], на проводе — подряд.
    pub units: Vec<[u8; 3]>,
}

pub const LED_GROUPS_READ: usize = 15;
pub const LED_UNITS_PER_GROUP: usize = 10;

pub fn parse_led_config(data: &[u8]) -> Result<LedConfig, String> {
    let need = 20 + LED_GROUPS_READ * LED_UNITS_PER_GROUP * 3;
    if data.len() < need {
        return Err(format!(
            "LED-блоб слишком короткий: {} < {need}",
            data.len()
        ));
    }
    let mut reserve = [0u8; 11];
    reserve.copy_from_slice(&data[9..20]);
    let mut units = Vec::with_capacity(LED_GROUPS_READ * LED_UNITS_PER_GROUP);
    for i in 0..LED_GROUPS_READ * LED_UNITS_PER_GROUP {
        let o = 20 + i * 3;
        units.push([data[o], data[o + 1], data[o + 2]]);
    }
    Ok(LedConfig {
        version: [data[0], data[1]],
        config_type: data[2],
        loop_start: data[3],
        loop_end: data[4],
        loop_time: data[5],
        light_scale: data[6],
        rgb_num: data[7],
        mode: data[8],
        reserve,
        units,
    })
}

pub fn serialize_led_config(cfg: &LedConfig) -> Vec<u8> {
    let mut out = Vec::with_capacity(20 + cfg.units.len() * 3);
    out.extend_from_slice(&cfg.version);
    out.extend_from_slice(&[
        cfg.config_type,
        cfg.loop_start,
        cfg.loop_end,
        cfg.loop_time,
        cfg.light_scale,
        cfg.rgb_num,
        cfg.mode,
    ]);
    out.extend_from_slice(&cfg.reserve);
    for u in &cfg.units {
        out.extend_from_slice(u);
    }
    out
}

/// Блоб для записи LED: устройство хранит ровно LED_BLOB_LEN байт
/// (49 пакетов) и не подтверждает 50-й пакет данных, что показал живой
/// тест записи 500-байтного steady-блоба (16 групп). Поэтому сериализация
/// для записи урезается/дополняется нулями до 490 байт: у steady лишняя
/// 16-я группа целиком нулевая, у остальных режимов недостающий хвост —
/// нули, которые устройство и так отдаёт при чтении.
pub fn serialize_led_write_blob(cfg: &LedConfig) -> Vec<u8> {
    let mut out = serialize_led_config(cfg);
    out.resize(LED_BLOB_LEN, 0);
    out
}

impl LedConfig {
    /// Режим Steady одним цветом (аналог `SetSteady`): 5 активных групп,
    /// первый юнит каждой — заданный цвет, остальные — чёрные.
    pub fn set_steady(&mut self, rgb: [u8; 3], brightness: u8) {
        self.mode = 5;
        self.rgb_num = 5;
        self.loop_end = 0;
        self.config_type = 0;
        self.light_scale = brightness;
        self.units = vec![[0, 0, 0]; 16 * LED_UNITS_PER_GROUP];
        for g in 0..5 {
            self.units[g * LED_UNITS_PER_GROUP] = rgb;
        }
    }
    /// Режим Streamlined (аналог `SetStreamlined`): скорость 0..=100 →
    /// loop_time = 100 − speed. 10 юнитов группы — это КАДРЫ анимации,
    /// а не одновременно горящие светодиоды: устройство проигрывает их
    /// по кругу с периодом loop_time (в режиме Breathing кадры чередуют
    /// цвет/чёрный — тем же механизмом). Данные — покадровая палитра
    /// референса flydigictl (`ledUnits[0]`, getLedGroupList(0, 5)):
    /// 6 радужных кадров + 4 синих на группу. Заливка всех кадров одним
    /// цветом давала статичную радугу без смены цвета (замечание
    /// пользователя 2026-12-06).
    pub fn set_streamlined(&mut self, speed: u8, brightness: u8) {
        self.mode = 1;
        self.config_type = 0;
        self.loop_start = 0;
        self.loop_end = 5;
        self.loop_time = 100u8.saturating_sub(speed.min(100));
        self.rgb_num = 5;
        self.light_scale = brightness;
        const FRAMES: [[[u8; 3]; LED_UNITS_PER_GROUP]; 5] = [
            [
                [50, 50, 0],
                [0, 100, 0],
                [0, 50, 50],
                [0, 0, 100],
                [50, 0, 50],
                [100, 0, 0],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
            ],
            [
                [24, 76, 0],
                [0, 76, 24],
                [0, 0, 100],
                [24, 0, 76],
                [76, 0, 24],
                [76, 24, 0],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
            ],
            [
                [0, 100, 0],
                [0, 50, 50],
                [0, 50, 50],
                [50, 0, 50],
                [100, 0, 0],
                [50, 50, 0],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
            ],
            [
                [100, 0, 0],
                [50, 50, 0],
                [0, 100, 0],
                [0, 50, 50],
                [0, 0, 100],
                [50, 0, 50],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
            ],
            [
                [76, 24, 0],
                [24, 76, 0],
                [0, 76, 24],
                [0, 76, 24],
                [24, 0, 76],
                [76, 0, 24],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
                [0, 116, 255],
            ],
        ];
        self.units = vec![[0, 0, 0]; 16 * LED_UNITS_PER_GROUP];
        for (g, frames) in FRAMES.iter().enumerate() {
            for (u, color) in frames.iter().enumerate() {
                self.units[g * LED_UNITS_PER_GROUP + u] = *color;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_blob() -> Vec<u8> {
        let mut d = vec![0u8; CONFIG_BLOB_LEN];
        d[0] = 0;
        d[1] = 2;
        d[2] = 52;
        d[3] = 32;
        d[4] = 5;
        d[7] = 0x11;
        d[13] = 255;
        d[16] = 254;
        d[109] = 1;
        d[110] = 15;
        d[145] = 0;
        d[225..230].copy_from_slice(&[0xFF; 5]);
        d[518] = 0xFF;
        d[519] = 0xFF;
        d
    }

    #[test]
    fn config_roundtrip_is_bit_exact() {
        let blob = sample_blob();
        let cfg = parse_config(&blob).unwrap();
        assert_eq!(cfg.version, [0, 2]);
        assert_eq!(cfg.package_length, 51);
        assert_eq!(cfg.keys.len(), 32);
        assert_eq!(cfg.keys[0].target, 255);
        assert_eq!(cfg.keys[1].target, 254);
        assert!(cfg.motor.main_switch);
        assert_eq!(serialize_config(&cfg), blob);
    }

    #[test]
    fn config_rejects_default_and_short() {
        assert!(parse_config(&[0u8; 100]).is_err());
        let mut d = sample_blob();
        d[1] = 0;
        assert!(parse_config(&d).is_err());
    }

    #[test]
    fn reader_collects_in_order_only() {
        let blob = sample_blob();
        let mut reader = ConfigReader::new(false);
        for i in 0..CONFIG_PACKETS {
            let mut r = [0u8; 32];
            r[0] = 0x04;
            r[3] = i as u8;
            r[5..15].copy_from_slice(&blob[i * 10..i * 10 + 10]);
            r[15] = CMD_READ_CONFIG;
            assert_eq!(reader.feed(&r, false), FeedOutcome::Accepted, "packet {i}");
        }
        assert!(reader.is_finished());
        assert_eq!(reader.data().unwrap(), &blob[..]);
    }

    #[test]
    fn reader_buffers_out_of_order_and_merges_across_attempts() {
        // Живой Vader 2 теряет пакеты передачи в каждой попытке —
        // ридер обязан дособирать недостающее из повторных передач:
        // пакеты принимаются в любом порядке, дубли не теряют принятое.
        let blob = sample_blob();
        let packet = |i: usize| {
            let mut r = [0u8; 32];
            r[0] = 0x04;
            r[3] = i as u8;
            r[5..15].copy_from_slice(&blob[i * 10..i * 10 + 10]);
            r[15] = CMD_READ_CONFIG;
            r
        };
        let mut reader = ConfigReader::new(false);
        // «Попытка 1»: чётные пакеты + пропуск + дубль.
        for i in (0..CONFIG_PACKETS).step_by(2) {
            assert_eq!(reader.feed(&packet(i), false), FeedOutcome::Accepted);
        }
        assert!(!reader.is_finished());
        assert_eq!(reader.feed(&packet(0), false), FeedOutcome::Duplicate);
        // «Попытка 2» (без reset): все пакеты заново — чётные дубли,
        // нечётные дособирают блоб.
        for i in 0..CONFIG_PACKETS {
            let want = if i % 2 == 0 {
                FeedOutcome::Duplicate
            } else {
                FeedOutcome::Accepted
            };
            assert_eq!(reader.feed(&packet(i), false), want, "packet {i}");
        }
        assert!(reader.is_finished());
        assert_eq!(reader.data().unwrap(), &blob[..]);
        // Reset возвращает аккумулятор в исходное состояние.
        reader.reset();
        assert!(!reader.is_finished());
        assert_eq!(reader.feed(&packet(1), false), FeedOutcome::Accepted);
    }

    /// Синтетический V1-блоб по земельным меткам живого Vader 2
    /// (DeviceType 20, 2026-12-12): имя GBK «我的默认配置», LED
    /// (32, mode 0, period 30, light 0, 00 74 FF ×2), дефолтные стики.
    fn sample_v1_blob() -> Vec<u8> {
        let mut d = Vec::with_capacity(520);
        d.extend_from_slice(&[0, 1]);
        d.extend_from_slice(&[
            0xce, 0xd2, 0xb5, 0xc4, 0xc4, 0xac, 0xc8, 0xcf, 0xc5, 0xe4, 0xd6, 0xc3,
        ]);
        d.extend_from_slice(&[32, 0, 30, 0, 0, 116, 255, 0, 116, 255]);
        let mut keys = [0xFFu8; 32];
        keys[16] = 0x0E;
        keys[17] = 0x0F;
        keys[18] = 0x04;
        keys[19] = 0x05;
        keys[20] = 0x01;
        keys[21] = 0x03;
        d.extend_from_slice(&keys);
        d.extend_from_slice(&[0, 64, 64, 127, 127, 0, 64, 64, 127, 127]);
        d.extend_from_slice(&[0, 127, 127, 255, 255, 0, 127, 127, 255, 255]);
        d.extend_from_slice(&[2, 16, 0, 7, 25, 0, 0]); // motion (живой пад)
        d.push(0); // motor level
        d.extend_from_slice(&[0, 0]); // lunpan
        d.extend_from_slice(&[1, 0, 0, 0, 0, 0, 16, 4, 0, 1, 10, 0, 5, 1]);
        d.resize(520, 0xFF);
        d
    }

    #[test]
    fn v1_config_parses_live_landmarks_and_roundtrips() {
        let blob = sample_v1_blob();
        assert!(is_v1_config(&blob));
        // V2-парсер поколение V1 отвергает (как flydigictl).
        assert!(parse_config(&blob).is_err());
        let cfg = parse_config_v1(&blob).unwrap();
        assert_eq!(cfg.version, [0, 1]);
        assert_eq!(config_name_v1(&cfg.name_raw), "我的默认配置");
        assert_eq!(cfg.led.header, 32);
        assert_eq!(cfg.led.mode, 0);
        assert_eq!(cfg.led.period, 30);
        assert_eq!(cfg.led.light, 0);
        assert_eq!(cfg.led.color0, [0, 116, 255]);
        assert_eq!(cfg.led.color1, [0, 116, 255]);
        assert_eq!(cfg.keys[16], 0x0E);
        assert_eq!(cfg.keys[0], 0xFF);
        assert_eq!(cfg.joy, [0, 64, 64, 127, 127, 0, 64, 64, 127, 127]);
        assert_eq!(cfg.reserved_66_76[3], 255);
        assert_eq!(cfg.motion.map_type, 2);
        assert_eq!(cfg.motion.open_key_id, 16);
        assert_eq!(cfg.motion.zero, 7);
        assert_eq!(cfg.motion.sensitivity, 25);
        assert_eq!(cfg.motor_level, 0);
        assert_eq!(&cfg.macro_tail, &blob[86..]);
        // Roundtrip побитово.
        assert_eq!(serialize_config_v1(&cfg), blob);
    }

    #[test]
    fn v1_config_rejects_short_and_wrong_version() {
        assert!(!is_v1_config(&[0u8; 40]));
        assert!(parse_config_v1(&[0u8; 40]).is_err());
        let mut d = sample_v1_blob();
        d[1] = 3;
        assert!(!is_v1_config(&d));
        assert!(parse_config_v1(&d).is_err());
    }

    #[test]
    fn write_parcels_reject_oversized_data() {
        // Аудит 2026-12-10: >255 пакетов раньше молча truncat'ились (u8).
        let big = vec![0u8; 256 * PARCEL_LEN];
        assert!(build_write_parcels(&big, 0, false).is_err());
        assert!(build_write_parcels(&big, 0, true).is_err());
        assert!(ConfigWriteSession::try_new(&big, 0, false).is_err());
        // Ровно 255 пакетов — ещё помещается.
        let max_ok = vec![0u8; 255 * PARCEL_LEN];
        assert_eq!(build_write_parcels(&max_ok, 0, false).unwrap().len(), 256);
    }

    #[test]
    fn write_parcels_match_flydigictl_layout() {
        let data: Vec<u8> = (0..25u8).collect();
        let parcels = build_write_parcels(&data, 3, false).unwrap();
        assert_eq!(parcels.len(), 4);
        assert_eq!(&parcels[0][..5], &[5, 234, 3, 160, 3]);
        assert_eq!(parcels[1][0], 5);
        assert_eq!(parcels[1][1], 34);
        assert_eq!(&parcels[1][2..12], &data[0..10]);
        assert_eq!(parcels[1][12], 160);
        assert_eq!(parcels[1][13], 0);
        assert_eq!(&parcels[3][2..7], &data[20..25]);
        let led = build_write_parcels(&data, 3, true).unwrap();
        assert_eq!(&led[0][..4], &[5, 231, 3, 3]);
        assert_eq!(led[1][1], 51);
    }

    #[test]
    fn write_session_accepts_chunk_index_acks() {
        let data: Vec<u8> = (0..25u8).collect();
        let mut s = ConfigWriteSession::try_new(&data, 3, false).unwrap();
        assert_eq!(s.parcel_count(), 4);
        for i in 0..4 {
            assert!(s.next_packet().is_some());
            assert!(s.on_ack(i as u8), "chunk {i}");
        }
        assert!(s.is_finished());
        assert!(s.next_packet().is_none());
    }

    #[test]
    fn write_session_accepts_parcel_index_acks() {
        let data: Vec<u8> = (0..25u8).collect();
        let mut s = ConfigWriteSession::try_new(&data, 3, false).unwrap();
        assert!(s.on_ack(0));
        assert!(s.on_ack(0));
        assert!(s.on_ack(1));
        assert!(s.on_ack(2));
        assert!(s.is_finished());
    }

    #[test]
    fn write_session_accepts_header_ack_255() {
        let data: Vec<u8> = (0..25u8).collect();
        let mut s = ConfigWriteSession::try_new(&data, 3, false).unwrap();
        assert!(s.on_ack(255));
        assert_eq!(s.index(), 1);
        assert!(s.on_ack(0));
        assert_eq!(s.index(), 2);
    }

    #[test]
    fn write_session_ignores_stale_ack_and_retries() {
        let data: Vec<u8> = (0..25u8).collect();
        let mut s = ConfigWriteSession::try_new(&data, 3, false).unwrap();
        assert!(s.on_ack(0));
        assert!(s.on_ack(0), "первый data-ACK фиксирует chunk-схему");
        assert!(!s.on_ack(0), "устаревший ACK");
        assert!(!s.on_ack(2), "номер_index-схемы при зафиксированной chunk");
        assert!(s.on_ack(1), "chunk-ACK следующего пакета");
        assert!(s.on_timeout());
        assert!(s.on_timeout());
        assert!(!s.on_timeout());
        assert_eq!(s.index(), 3);
        assert_eq!(s.attempts(), 3);
    }

    #[test]
    fn led_roundtrip_and_steady() {
        let mut d = vec![0u8; LED_BLOB_LEN];
        d[1] = 1;
        d[8] = 5;
        d[20] = 0xAA;
        let cfg = parse_led_config(&d).unwrap();
        assert_eq!(cfg.units[0], [0xAA, 0, 0]);
        let mut cfg2 = cfg.clone();
        cfg2.set_steady([255, 0, 0], 80);
        assert_eq!(cfg2.mode, 5);
        assert_eq!(cfg2.units[0], [255, 0, 0]);
        assert_eq!(cfg2.units[10], [255, 0, 0]);
        let out = serialize_led_config(&cfg);
        assert_eq!(&out[..20], &d[..20]);
        let write_blob = serialize_led_write_blob(&cfg2);
        assert_eq!(write_blob.len(), LED_BLOB_LEN);
        assert_eq!(
            &write_blob[..],
            &serialize_led_config(&cfg2)[..LED_BLOB_LEN]
        );
    }

    #[test]
    fn write_session_can_skip_unacked_packet() {
        let data: Vec<u8> = (0..25u8).collect();
        let mut s = ConfigWriteSession::try_new(&data, 3, false).unwrap();
        assert!(s.on_ack(0));
        assert!(s.on_timeout());
        assert!(s.on_timeout());
        assert!(!s.on_timeout());
        s.skip_unacked();
        assert_eq!(s.index(), 2);
        assert_eq!(s.attempts(), 0);
        assert!(s.on_ack(2));
        assert_eq!(s.index(), 3);
    }

    #[test]
    fn streamlined_uses_reference_animation_frames() {
        let mut d = vec![0u8; LED_BLOB_LEN];
        d[1] = 1;
        let mut cfg = parse_led_config(&d).unwrap();
        cfg.set_steady([10, 20, 30], 50);
        cfg.set_streamlined(40, 70);
        assert_eq!(cfg.mode, 1);
        assert_eq!(cfg.loop_time, 60);
        assert_eq!(cfg.rgb_num, 5);
        assert_eq!(cfg.light_scale, 70);
        assert_eq!(cfg.loop_start, 0);
        assert_eq!(cfg.config_type, 0);
        // Покадровая палитра flydigictl ledUnits[0]: кадры группы разные,
        // последние четыре — синие; статичная заливка одним цветом — баг.
        assert_eq!(cfg.units[0], [50, 50, 0]);
        assert_eq!(cfg.units[5], [100, 0, 0]);
        assert_eq!(cfg.units[6], [0, 116, 255]);
        assert_eq!(cfg.units[9], [0, 116, 255]);
        assert_eq!(cfg.units[LED_UNITS_PER_GROUP], [24, 76, 0]);
        assert_eq!(cfg.units[4 * LED_UNITS_PER_GROUP], [76, 24, 0]);
        for g in 0..5 {
            let frames = &cfg.units[g * LED_UNITS_PER_GROUP..(g + 1) * LED_UNITS_PER_GROUP];
            assert!(
                frames.windows(2).any(|w| w[0] != w[1]),
                "группа {g}: кадры анимации не должны быть одинаковыми"
            );
        }
        assert!(
            cfg.units[5 * LED_UNITS_PER_GROUP..]
                .iter()
                .all(|u| *u == [0, 0, 0]),
            "группы за пределами палитры обязаны остаться чёрными"
        );
    }

    #[test]
    fn requests_and_ack() {
        assert_eq!(&read_config_request(false, 2)[..3], &[5, 235, 2]);
        assert_eq!(&read_config_request(true, 0)[..2], &[5, 229]);
        let mut r = [0u8; 32];
        r[0] = 0x04;
        r[3] = 7;
        r[15] = CMD_WRITE_CONFIG;
        assert_eq!(write_ack(&r, false), Some(7));
        r[1] = 0xFE;
        assert_eq!(write_ack(&r, false), None);
    }

    #[test]
    fn config_packet_rejects_short_reports() {
        // Регрессия (фаззинг 2026-12-07): is_config_packet/write_ack читают
        // report[15], поэтому репорт короче 16 байт обязан отклоняться без паники.
        let mut r = [0u8; 15];
        r[0] = 0x04;
        r[3] = 0;
        assert!(!is_config_packet(&r, false));
        assert!(!is_config_packet(&r, true));
        assert_eq!(write_ack(&r, false), None);
        assert_eq!(write_ack(&r, true), None);
        let mut r16 = [0u8; 16];
        r16[0] = 0x04;
        r16[15] = CMD_READ_CONFIG;
        assert!(is_config_packet(&r16, false));
    }

    #[test]
    fn config_reader_rejects_index_equal_to_total() {
        // Регрессия (фаззинг 2026-12-07): idx == total раньше проходил
        // проверку idx > total и выходил за буфер (start = 52 * 10 при len 520).
        for (led, total, cmd) in [
            (false, CONFIG_PACKETS, CMD_READ_CONFIG),
            (true, LED_PACKETS, CMD_READ_LED_CONFIG),
        ] {
            let mut reader = ConfigReader::new(led);
            let mut r = [0u8; 32];
            r[0] = 0x04;
            r[3] = total as u8;
            r[15] = cmd;
            assert_eq!(reader.feed(&r, led), FeedOutcome::Invalid);
            assert!(!reader.is_finished());
            assert_eq!(reader.feed(&[0x04; 15], led), FeedOutcome::Invalid);
        }
    }
}
