//! Платформенная абстракция (PAL).
//!
//! Всё ОС-специфичное — за этими trait-ами; реализации выбираются через `cfg(target_os)`.
//! Ядро (`flydigi-proto`, `input-engine`, `vdev`) от ОС не зависит.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    /// Родная io-ошибка с сохранением ErrorKind (WouldBlock/ENODEV/EACCES
    /// различимы вызывающему; аудит 2026-12-10: раньше всё сплющивалось
    /// в Other(String) с потерей kind).
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("platform error: {0}")]
    Other(String),
}

/// «Операция не реализована бэкендом» — Io с ErrorKind::Unsupported, а не
/// Other(String): вызывающий обязан отличать отсутствие реализации от
/// боевой ошибки (аудит 2026-12-10, этап 6).
fn unsupported_here(message: &str) -> PlatformError {
    PlatformError::Io(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        message.to_string(),
    ))
}

/// Команда вибрации с РАЗДЕЛЬНЫМИ каналами: основные моторы и триггеры
/// не обязаны зеркалить друг друга. evdev FF_RUMBLE несёт только
/// strong/weak для основных моторов, поэтому триггерные каналы при
/// `from_ff` остаются нулевыми, а не копией основных (как было раньше:
/// демон слал `rumble_packet(l, r, l, r)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RumbleCommand {
    pub left: u16,
    pub right: u16,
    pub left_trigger: u16,
    pub right_trigger: u16,
}

impl RumbleCommand {
    pub const STOP: Self = Self {
        left: 0,
        right: 0,
        left_trigger: 0,
        right_trigger: 0,
    };

    pub fn from_ff(strong: u16, weak: u16) -> Self {
        Self {
            left: strong,
            right: weak,
            left_trigger: 0,
            right_trigger: 0,
        }
    }

    pub fn is_stop(&self) -> bool {
        *self == Self::STOP
    }

    /// Покомпонентный максимум двух команд (микширование источников).
    pub fn max(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            right: self.right.max(other.right),
            left_trigger: self.left_trigger.max(other.left_trigger),
            right_trigger: self.right_trigger.max(other.right_trigger),
        }
    }

    /// Масштабирование общим уровнем вибрации (0..=100 %).
    pub fn scaled(self, percent: u8) -> Self {
        let p = u32::from(percent.min(100));
        let s = |v: u16| ((u32::from(v) * p + 50) / 100) as u16;
        Self {
            left: s(self.left),
            right: s(self.right),
            left_trigger: s(self.left_trigger),
            right_trigger: s(self.right_trigger),
        }
    }
}

/// Единый арбитр вибрации: FF из игры, IPC-rumble (CLI/UI) и rumble комбо
/// пишут в один физический канал устройства. Итог — покомпонентный максимум
/// активных источников; стоп одного источника не гасит остальные
/// (аудит 2026-12-04, P1). Чистая логика без I/O, время передаётся явно.
#[derive(Debug)]
pub struct RumbleMixer {
    ff: RumbleCommand,
    ipc: RumbleCommand,
    ipc_until: Option<std::time::Instant>,
    combo: RumbleCommand,
    combo_until: Option<std::time::Instant>,
    /// Общий уровень вибрации профиля, 0..=100 %.
    level_percent: u8,
    last_sent: RumbleCommand,
    /// Аудит 2026-12-10 (P1): физическое устройство вибрирует, пока не
    /// получит нулевой пакет. Если предыдущий демон умер посреди FF,
    /// новый миксер обязан один раз отправить STOP при старте сессии —
    /// иначе остаточная вибрация живёт до следующего FF от игры.
    stop_pending: bool,
}

impl Default for RumbleMixer {
    fn default() -> Self {
        Self {
            ff: RumbleCommand::STOP,
            ipc: RumbleCommand::STOP,
            ipc_until: None,
            combo: RumbleCommand::STOP,
            combo_until: None,
            level_percent: 100,
            last_sent: RumbleCommand::STOP,
            // Первый poll при тишине отправит один STOP-пакет (см. poll):
            // устройство могло остаться вибрировать после смерти
            // предыдущего демона посреди FF-эффекта.
            stop_pending: true,
        }
    }
}

impl RumbleMixer {
    /// Новая команда FF-трекера (play/stop/watchdog/erase).
    pub fn set_ff(&mut self, cmd: RumbleCommand) {
        self.ff = cmd;
    }

    /// IPC-rumble с дедлайном авто-стопа.
    pub fn set_ipc(&mut self, cmd: RumbleCommand, until: std::time::Instant) {
        self.ipc = cmd;
        self.ipc_until = Some(until);
    }

    /// Rumble шага комбо с дедлайном авто-стопа.
    pub fn set_combo(&mut self, cmd: RumbleCommand, until: std::time::Instant) {
        self.combo = cmd;
        self.combo_until = Some(until);
    }

    /// Общий уровень вибрации из применённого профиля (0..=100 %).
    pub fn set_level(&mut self, percent: u8) {
        self.level_percent = percent.min(100);
    }

    /// Истёкшие источники гасятся; если итог изменился — вернуть команду
    /// для записи в устройство, иначе None (лишних пакетов нет).
    pub fn poll(&mut self, now: std::time::Instant) -> Option<RumbleCommand> {
        if self.ipc_until.map(|u| now >= u).unwrap_or(false) {
            self.ipc = RumbleCommand::STOP;
            self.ipc_until = None;
        }
        if self.combo_until.map(|u| now >= u).unwrap_or(false) {
            self.combo = RumbleCommand::STOP;
            self.combo_until = None;
        }
        // Общий уровень профиля масштабирует игровую FF и комбо.
        // IPC-проверка из UI не масштабируется здесь: UI сам применяет
        // уровень черновика, чтобы тест показывал ползунок до «Применить».
        let mix = self
            .ff
            .scaled(self.level_percent)
            .max(self.ipc)
            .max(self.combo.scaled(self.level_percent));
        // Аудит 2026-12-10 (P1): один безусловный STOP-пакет при старте,
        // только если микс тихий; при активной вибрации уходит она сама,
        // а остаточная после прошлого демона и так перекрыта.
        let initial_stop = self.stop_pending && mix == RumbleCommand::STOP;
        self.stop_pending = false;
        if initial_stop {
            return Some(RumbleCommand::STOP);
        }
        if mix != self.last_sent {
            self.last_sent = mix;
            Some(mix)
        } else {
            None
        }
    }
}

/// Виртуальный геймпад вывода.
pub trait VirtualPad: Send {
    fn send(&mut self, state: &flydigi_proto::DeviceState) -> Result<(), PlatformError>;

    /// Неблокирующий опрос FF-событий. Возвращает последнюю команду вибрации,
    /// `RumbleCommand::STOP` = стоп, None = событий нет. По умолчанию FF нет.
    fn poll_ff(&mut self) -> Result<Option<RumbleCommand>, PlatformError> {
        Ok(None)
    }
}

/// Виртуальная клавиатура вывода (Фаза 3: действия Key/Turbo/Toggle из движка).
/// Коды — строки evdev-вида ("KEY_LEFTSHIFT", "KEY_A", ...); неизвестный код — ошибка.
pub trait VirtualKeyboard: Send {
    fn send_key(&mut self, code: &str, pressed: bool) -> Result<(), PlatformError>;
}

/// Виртуальная мышь вывода (Фаза 3: кнопки; движение — Фаза 4, gyro/stick->mouse).
/// Коды кнопок — строки evdev-вида ("BTN_LEFT", "BTN_RIGHT", "BTN_MIDDLE", ...).
pub trait VirtualMouse: Send {
    fn send_button(&mut self, button: &str, pressed: bool) -> Result<(), PlatformError>;
    // Аудит 2026-12-10: молчаливый Ok по умолчанию терял движение мыши
    // на бэкенде, забывшем переопределить метод. Теперь — явная ошибка.
    fn move_by(&mut self, _dx: i32, _dy: i32) -> Result<(), PlatformError> {
        Err(unsupported_here(
            "виртуальная мышь бэкенда не поддерживает move_by",
        ))
    }
    fn wheel(&mut self, _delta: i32) -> Result<(), PlatformError> {
        Err(unsupported_here(
            "виртуальная мышь бэкенда не поддерживает wheel",
        ))
    }
}

/// Физическая мышь ввода для mouse→stick (Фаза 4).
/// poll_delta неблокирующе возвращает суммарные дельты REL_X/REL_Y
/// с прошлого вызова; (0, 0), если движения не было.
pub trait PhysicalMouse: Send {
    fn poll_delta(&mut self) -> Result<(i32, i32), PlatformError>;
}

/// Фабрика виртуальных устройств вывода.
pub trait OutputBackend: Send + Sync {
    fn create_pad(&self, model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError>;
    fn create_keyboard(&self) -> Result<Box<dyn VirtualKeyboard>, PlatformError> {
        Err(unsupported_here(
            "виртуальная клавиатура не поддерживается этим бэкендом",
        ))
    }
    fn create_mouse(&self) -> Result<Box<dyn VirtualMouse>, PlatformError> {
        Err(unsupported_here(
            "виртуальная мышь не поддерживается этим бэкендом",
        ))
    }
    fn create_physical_mouse(&self) -> Result<Box<dyn PhysicalMouse>, PlatformError> {
        Err(unsupported_here(
            "физическая мышь не поддерживается этим бэкендом",
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotplugEvent {
    Connected {
        vid: u16,
        pid: u16,
        /// Syspath hidraw-интерфейса (различает интерфейсы одного устройства).
        path: String,
    },
    Disconnected {
        vid: u16,
        pid: u16,
        path: String,
    },
}

/// Мониторинг подключения/отключения устройств.
pub trait HotplugMonitor: Send {
    fn next_event(&mut self) -> Option<HotplugEvent>;
}

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn cmd(left: u16, right: u16) -> RumbleCommand {
        RumbleCommand {
            left,
            right,
            left_trigger: 0,
            right_trigger: 0,
        }
    }

    #[test]
    fn mixer_idle_sends_nothing_after_initial_stop() {
        // Аудит 2026-12-10 (P1): первый poll при тишине обязан отправить
        // один STOP (гасит остаточную вибрацию после смерти прошлого
        // демона); дальше тишина не плодит пакеты.
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        assert_eq!(m.poll(now), Some(RumbleCommand::STOP));
        assert_eq!(m.poll(now), None);
    }

    #[test]
    fn mixer_first_poll_with_active_ff_sends_ff_not_stop() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_ff(cmd(0x4000, 0x2000));
        assert_eq!(m.poll(now), Some(cmd(0x4000, 0x2000)));
        assert_eq!(m.poll(now), None);
    }

    #[test]
    fn mixer_level_scales_ff_and_combo_but_not_ipc() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_level(50);
        m.set_ff(cmd(0x8000, 0x4000));
        assert_eq!(m.poll(now), Some(cmd(0x4000, 0x2000)));
        // IPC-проверка из UI уже масштабирована уровнем черновика.
        m.set_ipc(cmd(0x8000, 0x8000), now + Duration::from_secs(2));
        assert_eq!(m.poll(now), Some(cmd(0x8000, 0x8000)));
        assert_eq!(cmd(0xFFFF, 0x0000).scaled(0), RumbleCommand::STOP);
        assert_eq!(cmd(0x8000, 0x8000).scaled(100), cmd(0x8000, 0x8000));
    }

    #[test]
    fn mixer_ff_stop_does_not_kill_ipc_rumble() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_ipc(cmd(0x8000, 0x8000), now + Duration::from_secs(2));
        assert_eq!(m.poll(now), Some(cmd(0x8000, 0x8000)));
        // FF-watchdog прислал STOP, пока IPC-rumble ещё активен.
        m.set_ff(RumbleCommand::STOP);
        assert_eq!(m.poll(now), None);
        // Стоп FF не должен был уйти в устройство: итог не изменился.
        m.set_ff(cmd(0x1000, 0));
        assert_eq!(m.poll(now), None);
        // IPC истёк — остался только FF.
        assert_eq!(m.poll(now + Duration::from_secs(3)), Some(cmd(0x1000, 0)));
    }

    #[test]
    fn mixer_takes_max_and_expires_sources_independently() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_ff(cmd(0x4000, 0x1000));
        m.set_combo(cmd(0x1000, 0x9000), now + Duration::from_millis(100));
        assert_eq!(m.poll(now), Some(cmd(0x4000, 0x9000)));
        // Комбо истекло — остаётся FF.
        assert_eq!(
            m.poll(now + Duration::from_millis(150)),
            Some(cmd(0x4000, 0x1000))
        );
        // FF остановился — полный стоп.
        m.set_ff(RumbleCommand::STOP);
        assert_eq!(
            m.poll(now + Duration::from_millis(200)),
            Some(RumbleCommand::STOP)
        );
        assert_eq!(m.poll(now + Duration::from_millis(300)), None);
    }

    #[test]
    fn mixer_ipc_expiry_stops_only_ipc() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_ff(cmd(0x2000, 0x2000));
        m.set_ipc(cmd(0xF000, 0), now + Duration::from_millis(50));
        assert_eq!(m.poll(now), Some(cmd(0xF000, 0x2000)));
        assert_eq!(
            m.poll(now + Duration::from_millis(60)),
            Some(cmd(0x2000, 0x2000))
        );
    }
}
