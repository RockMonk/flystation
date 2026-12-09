//! Движок ремапа: кнопка->кнопка/клавиша/мышь, mute, swap, Turbo/Toggle,
//! активаторы, Shift-слои, шорткаты, слоты, комбо, зоны, gyro, stick/mouse.
//!
//! Чистая логика, без ОС и I/O. Время передаётся явно (now_ms) — тесты
//! детерминированы без VirtualClock. Горячий путь (до 1000 Гц) не делает
//! аллокаций в установившемся режиме: слои и настройки берутся по ссылке,
//! состояние кнопок — массивы по индексу ALL_BUTTONS, строки создаются
//! только в моменты нажатий/отпусканий.
//!
//! Нажатые клавиши/кнопки мыши хранятся с владельцами (слой, зона, комбо):
//! код отпускается, когда его отпустили ВСЕ владельцы. Смена слоя и смена
//! профиля обязательно досылают release — иначе клавиши залипали бы в
//! виртуальной клавиатуре (аудит 2026-12-04, P1).

use crate::activators::{Activator, ActivatorKind};
use crate::combos::{ComboEvent, ComboPlayer};
use crate::gyro::{virtual_gyro, GyroActivationMode, GyroProcessor};
use crate::layers::{LayerStack, ShortcutDetector, SlotHotkeyDetector};
use crate::profile::{Action, Profile};
use crate::radial::{sector_from_stick, RadialSnapshot, RADIAL_PULSE_MS};
use crate::stick_mouse::{MouseToStickProcessor, StickSide, StickToMouseProcessor};
use flydigi_proto::{Buttons, DeviceState, Hat};
use std::collections::HashMap;

pub const ALL_BUTTONS: [(&str, Buttons); 24] = [
    ("A", Buttons::A),
    ("B", Buttons::B),
    ("X", Buttons::X),
    ("Y", Buttons::Y),
    ("LB", Buttons::LB),
    ("RB", Buttons::RB),
    ("LS", Buttons::LS),
    ("RS", Buttons::RS),
    ("START", Buttons::START),
    ("BACK", Buttons::BACK),
    ("GUIDE", Buttons::GUIDE),
    ("M1", Buttons::M1),
    ("M2", Buttons::M2),
    ("M3", Buttons::M3),
    ("M4", Buttons::M4),
    ("C", Buttons::C),
    ("Z", Buttons::Z),
    ("LT", Buttons::LT_DIGITAL),
    ("RT", Buttons::RT_DIGITAL),
    ("DPAD_UP", Buttons::DPAD_UP),
    ("DPAD_DOWN", Buttons::DPAD_DOWN),
    ("DPAD_LEFT", Buttons::DPAD_LEFT),
    ("DPAD_RIGHT", Buttons::DPAD_RIGHT),
    ("CAPTURE", Buttons::CAPTURE),
];

const N: usize = ALL_BUTTONS.len();

pub fn parse_button(name: &str) -> Option<Buttons> {
    match name {
        "A" | "BTN_SOUTH" => Some(Buttons::A),
        "B" | "BTN_EAST" => Some(Buttons::B),
        "X" | "BTN_WEST" => Some(Buttons::X),
        "Y" | "BTN_NORTH" => Some(Buttons::Y),
        "LB" | "BTN_TL" | "L" => Some(Buttons::LB),
        "RB" | "BTN_TR" | "R" => Some(Buttons::RB),
        "LS" | "BTN_THUMBL" => Some(Buttons::LS),
        "RS" | "BTN_THUMBR" => Some(Buttons::RS),
        "START" | "BTN_START" | "PLUS" => Some(Buttons::START),
        "BACK" | "BTN_SELECT" | "MINUS" => Some(Buttons::BACK),
        "GUIDE" | "BTN_MODE" | "HOME" => Some(Buttons::GUIDE),
        "M1" | "BTN_TRIGGER_HAPPY1" => Some(Buttons::M1),
        "M2" | "BTN_TRIGGER_HAPPY2" => Some(Buttons::M2),
        "M3" | "BTN_TRIGGER_HAPPY3" => Some(Buttons::M3),
        "M4" | "BTN_TRIGGER_HAPPY4" => Some(Buttons::M4),
        "C" | "BTN_TRIGGER_HAPPY5" => Some(Buttons::C),
        "Z" | "BTN_TRIGGER_HAPPY6" => Some(Buttons::Z),
        "LT" | "LT_DIGITAL" | "BTN_TL2" | "ZL" => Some(Buttons::LT_DIGITAL),
        "RT" | "RT_DIGITAL" | "BTN_TR2" | "ZR" => Some(Buttons::RT_DIGITAL),
        "DPAD_UP" => Some(Buttons::DPAD_UP),
        "DPAD_DOWN" => Some(Buttons::DPAD_DOWN),
        "DPAD_LEFT" => Some(Buttons::DPAD_LEFT),
        "DPAD_RIGHT" => Some(Buttons::DPAD_RIGHT),
        "CAPTURE" | "BTN_TRIGGER_HAPPY7" => Some(Buttons::CAPTURE),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    pub code: String,
    pub pressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseEvent {
    pub button: String,
    pub pressed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RumbleEvent {
    pub left: u8,
    pub right: u8,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub duration_ms: u64,
}

/// Release-события, которые обязан дослать вызывающий (демон) перед
/// горячей заменой профиля: всё, что было зажато старым профилем.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ReleaseBatch {
    pub key_events: Vec<KeyEvent>,
    pub mouse_events: Vec<MouseEvent>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EngineOutput {
    pub pad: DeviceState,
    pub key_events: Vec<KeyEvent>,
    pub mouse_events: Vec<MouseEvent>,
    pub rumble_events: Vec<RumbleEvent>,
    /// Движение мыши за кадр от gyro (p4-5) и stick→mouse (p4-6).
    pub mouse_move: (i32, i32),
    pub active_layer: String,
    pub slot_request: Option<usize>,
    pub shortcut_action: Option<String>,
    /// Открытое radial-меню для оверлея; None — меню закрыто.
    pub radial_menu: Option<RadialSnapshot>,
    /// Текущее состояние главного выключателя gyro (для live-состояния UI).
    pub gyro_on: bool,
}

/// Владелец зажатой клавиши/кнопки мыши. Код отпускается, когда его
/// отпустили все владельцы (например, KEY_W могут держать и зона стика,
/// и ремап кнопки — отпускание одного не должно гасить другой).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Layer,
    Zone(usize),
    Combo(usize),
    Radial,
}

type HeldMap = HashMap<String, Vec<Owner>>;

/// Нажать код от имени владельца; событие press — только если код
/// до этого никто не держал. Lookup без аллокаций в установившемся режиме.
fn press_held(owners: &mut HeldMap, code: &str, owner: Owner, pressed: &mut Vec<String>) {
    if let Some(set) = owners.get_mut(code) {
        if !set.contains(&owner) {
            set.push(owner);
            if set.len() == 1 {
                pressed.push(code.to_string());
            }
        }
    } else {
        owners.insert(code.to_string(), vec![owner]);
        pressed.push(code.to_string());
    }
}

/// Отпустить код от имени владельца; событие release — только когда
/// не осталось ни одного владельца.
fn release_held(owners: &mut HeldMap, code: &str, owner: Owner, released: &mut Vec<String>) {
    if let Some(set) = owners.get_mut(code) {
        if let Some(pos) = set.iter().position(|o| *o == owner) {
            set.swap_remove(pos);
            if set.is_empty() {
                owners.remove(code);
                released.push(code.to_string());
            }
        }
    }
}

/// Отпустить все коды конкретного владельца (смена слоя, конец комбо).
fn release_owner(owners: &mut HeldMap, owner: Owner, released: &mut Vec<String>) {
    owners.retain(|code, set| {
        if let Some(pos) = set.iter().position(|o| *o == owner) {
            set.swap_remove(pos);
            if set.is_empty() {
                released.push(code.clone());
                return false;
            }
        }
        true
    });
}

/// Отпустить всё (смена профиля): вызывающий досылает эти release в PAL.
fn drain_held(owners: &mut HeldMap, released: &mut Vec<String>) {
    for (code, set) in owners.drain() {
        if !set.is_empty() {
            released.push(code);
        }
    }
}

/// Открытое radial-меню: имя, индекс кнопки-источника в ALL_BUTTONS,
/// выбранный сектор (None — стик в мёртвой зоне).
#[derive(Debug, Clone)]
struct RadialOpen {
    menu: String,
    source: usize,
    selected: Option<usize>,
}

/// Импульс действия выбранного сектора: цель (`key:`/`button:`/`mouse:`)
/// удерживается до `until`, затем отпускается.
#[derive(Debug, Clone)]
struct RadialPulse {
    target: String,
    until: u64,
}

#[derive(Debug)]
pub struct Engine {
    profile: Profile,
    prev_buttons: Buttons,
    prev_layer: String,
    toggle_latched: [bool; N],
    turbo_on: [bool; N],
    turbo_last_flip: [u64; N],
    activators: [Option<Activator>; N],
    pulse_until: [u64; N],
    prev_effective: [bool; N],
    key_owners: HeldMap,
    mouse_owners: HeldMap,
    layer_stack: LayerStack,
    shortcut_detector: ShortcutDetector,
    slot_detector: SlotHotkeyDetector,
    combo_players: Vec<Option<ComboPlayer>>,
    /// Аналоговые переопределения от комбо-макросов: (владелец-комбо,
    /// значение). Стик — (x, y), триггер — u8. Применяются поверх
    /// обработанного ввода, сбрасываются при остановке комбо-владельца.
    combo_stick: [Option<(usize, i16, i16)>; 2],
    combo_trigger: [Option<(usize, u8)>; 2],
    /// Turbo-состояние маппингов зон: (zone_idx, map_idx) -> (вкл, время последнего переключения).
    /// Повтор по времени — только через назначение Turbo, прямого таймера в зоне нет.
    zone_turbo: HashMap<(usize, usize), (bool, u64)>,
    /// Открытое radial-меню и импульс выбранного сектора (Фаза 4b).
    radial: Option<RadialOpen>,
    radial_pulse: Option<RadialPulse>,
    gyro_processor: GyroProcessor,
    /// Состояние переключения gyro (режим Toggle): вкл/выкл.
    gyro_toggle_on: bool,
    /// Главный выключатель gyro из маппинга (GyroToggle/GyroOn/GyroOff).
    /// None — явного переопределения не было: gyro-aim следует
    /// gyro.enabled профиля, а passthrough/virtual gyro в выходной
    /// пад работают как раньше. Some(true) — принудительно включить
    /// и aim, и выходной gyro; Some(false) — выключить всё.
    gyro_master_on: Option<bool>,
    /// Была ли зажата кнопка-активатор gyro на прошлом кадре (фронт для Toggle).
    prev_gyro_activation_held: bool,
    prev_now_ms: Option<u64>,
    stick_mouse_processor: StickToMouseProcessor,
    mouse_stick_processor: MouseToStickProcessor,
    pending_mouse_delta: (i32, i32),
}

impl Engine {
    pub fn new(profile: Profile) -> Self {
        let base = profile
            .layers
            .first()
            .map(|l| l.name.clone())
            .unwrap_or_else(|| "base".into());
        let shortcut_detector = ShortcutDetector::new(profile.shortcuts.clone())
            .unwrap_or_else(|_| ShortcutDetector::new(Vec::new()).unwrap());
        let slot_detector = SlotHotkeyDetector::new(profile.slot_hotkeys.clone())
            .unwrap_or_else(|_| SlotHotkeyDetector::new(Vec::new()).unwrap());
        let combo_players = vec![None; profile.combos.len()];
        Self {
            layer_stack: LayerStack::new(base.clone()),
            prev_layer: base,
            shortcut_detector,
            slot_detector,
            combo_players,
            combo_stick: [None; 2],
            combo_trigger: [None; 2],
            zone_turbo: HashMap::new(),
            radial: None,
            radial_pulse: None,
            gyro_processor: GyroProcessor::new(),
            gyro_toggle_on: false,
            gyro_master_on: None,
            prev_gyro_activation_held: false,
            prev_now_ms: None,
            stick_mouse_processor: StickToMouseProcessor::new(),
            mouse_stick_processor: MouseToStickProcessor::new(),
            pending_mouse_delta: (0, 0),
            profile,
            prev_buttons: Buttons::empty(),
            toggle_latched: [false; N],
            turbo_on: [false; N],
            turbo_last_flip: [0; N],
            activators: std::array::from_fn(|_| None),
            pulse_until: [0; N],
            prev_effective: [false; N],
            key_owners: HashMap::new(),
            mouse_owners: HashMap::new(),
        }
    }

    /// Отпустить все зажатые клавиши/кнопки мыши без смены профиля
    /// (mute вывода на время записи макроса). Вызывающий ОБЯЗАН дослать
    /// release в PAL, иначе коды залипнут. Движок продолжает обрабатывать
    /// ввод; физически зажатые кнопки после unmute не нажимаются повторно
    /// до нового нажатия (краевая логика prev_effective).
    pub fn release_held(&mut self) -> ReleaseBatch {
        self.radial = None;
        self.radial_pulse = None;
        let mut keys = Vec::new();
        let mut mouse = Vec::new();
        drain_held(&mut self.key_owners, &mut keys);
        drain_held(&mut self.mouse_owners, &mut mouse);
        ReleaseBatch {
            key_events: keys
                .into_iter()
                .map(|code| KeyEvent {
                    code,
                    pressed: false,
                })
                .collect(),
            mouse_events: mouse
                .into_iter()
                .map(|button| MouseEvent {
                    button,
                    pressed: false,
                })
                .collect(),
        }
    }

    /// Горячая замена профиля. Возвращает release-события для всего, что
    /// было зажато старым профилем — вызывающий ОБЯЗАН дослать их в
    /// виртуальные клавиатуру/мышь, иначе коды залипнут.
    pub fn set_profile(&mut self, profile: Profile) -> ReleaseBatch {
        let batch = self.release_held();
        self.profile = profile;
        self.prev_buttons = Buttons::empty();
        self.toggle_latched = [false; N];
        self.turbo_on = [false; N];
        self.turbo_last_flip = [0; N];
        self.activators = std::array::from_fn(|_| None);
        self.pulse_until = [0; N];
        self.prev_effective = [false; N];
        self.combo_players = vec![None; self.profile.combos.len()];
        self.combo_stick = [None; 2];
        self.combo_trigger = [None; 2];
        self.zone_turbo.clear();
        self.radial = None;
        self.radial_pulse = None;
        self.gyro_processor.reset();
        self.gyro_toggle_on = false;
        self.gyro_master_on = None;
        self.prev_gyro_activation_held = false;
        self.prev_now_ms = None;
        self.stick_mouse_processor.reset();
        self.mouse_stick_processor.reset();
        self.pending_mouse_delta = (0, 0);
        let base = self
            .profile
            .layers
            .first()
            .map(|l| l.name.clone())
            .unwrap_or_else(|| "base".into());
        self.prev_layer = base.clone();
        self.layer_stack = LayerStack::new(base);
        self.shortcut_detector = ShortcutDetector::new(self.profile.shortcuts.clone())
            .unwrap_or_else(|_| ShortcutDetector::new(Vec::new()).unwrap());
        self.slot_detector = SlotHotkeyDetector::new(self.profile.slot_hotkeys.clone())
            .unwrap_or_else(|_| SlotHotkeyDetector::new(Vec::new()).unwrap());
        batch
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Закрыть radial-меню и запустить действие выбранного сектора:
    /// макрос — стартом плеера, остальные цели — импульсом на
    /// RADIAL_PULSE_MS (см. обработку radial_pulse в process_with_dt).
    fn fire_radial(&mut self, now_ms: u64) {
        let Some(open) = self.radial.take() else {
            return;
        };
        let Some(sector_idx) = open.selected else {
            return;
        };
        let Some(sector) = self
            .profile
            .radial_menus
            .iter()
            .find(|m| m.name == open.menu)
            .and_then(|m| m.sectors.get(sector_idx))
        else {
            return;
        };
        if let Some(name) = sector.target.strip_prefix("combo:") {
            if let Some(idx) = self.profile.combos.iter().position(|c| c.name == name) {
                let slot = &mut self.combo_players[idx];
                if slot.is_none() {
                    *slot = Some(ComboPlayer::new(self.profile.combos[idx].clone()));
                }
                if let Some(player) = slot.as_mut() {
                    if !player.is_running() {
                        player.start(now_ms);
                    }
                }
            }
            return;
        }
        self.radial_pulse = Some(RadialPulse {
            target: sector.target.clone(),
            until: now_ms + RADIAL_PULSE_MS,
        });
    }

    /// Дельты физической мыши для mouse→stick (p4-6): демон копит их
    /// между кадрами пада и передаёт сюда; process применяет сумму
    /// один раз и сбрасывает накопленное.
    pub fn feed_mouse_delta(&mut self, dx: i32, dy: i32) {
        self.pending_mouse_delta.0 = self.pending_mouse_delta.0.saturating_add(dx);
        self.pending_mouse_delta.1 = self.pending_mouse_delta.1.saturating_add(dy);
    }

    /// Кадр с целым dt из разницы now_ms (совместимость с тестами).
    pub fn process(&mut self, input: &DeviceState, now_ms: u64) -> EngineOutput {
        let dt_ms = self
            .prev_now_ms
            .map(|prev| now_ms.saturating_sub(prev))
            .unwrap_or(16) as f32;
        self.process_with_dt(input, now_ms, dt_ms)
    }

    /// Кадр с явным дробным dt (мс). Демон передаёт dt по Instant между
    /// кадрами — без квантования в целые миллисекунды на 1000 Гц.
    pub fn process_with_dt(
        &mut self,
        input: &DeviceState,
        now_ms: u64,
        dt_ms: f32,
    ) -> EngineOutput {
        let mut pad = *input;
        let (lx, ly) = self.profile.analog.left_stick.process(input.lx, input.ly);
        let (rx, ry) = self.profile.analog.right_stick.process(input.rx, input.ry);
        pad.lx = lx;
        pad.ly = ly;
        pad.rx = rx;
        pad.ry = ry;
        pad.lt = self.profile.analog.left_trigger.process(input.lt);
        pad.rt = self.profile.analog.right_trigger.process(input.rt);

        let mut key_events = Vec::new();
        let mut mouse_events = Vec::new();
        let mut rumble_events = Vec::new();
        let mut pressed_keys = Vec::new();
        let mut released_keys = Vec::new();
        let mut pressed_mouse = Vec::new();
        let mut released_mouse = Vec::new();

        // Shift (p4-2): Shift-кнопки базового слоя удерживают целевой слой.
        if let Some(base) = self.profile.layers.first() {
            for (name, action) in &base.map {
                if let Action::Shift { layer: target } = action {
                    if let Some(flag) = parse_button(name) {
                        if input.buttons.contains(flag) {
                            self.layer_stack.activate_shift(target);
                        } else if self.prev_buttons.contains(flag) {
                            self.layer_stack.release_shift(target);
                        }
                    }
                }
            }
        }
        let shortcut_action = self.shortcut_detector.update(input.buttons);
        let slot_request = self.slot_detector.update(input.buttons).or_else(|| {
            shortcut_action
                .as_deref()
                .and_then(|a| a.strip_prefix("slot:"))
                .and_then(|n| n.parse::<usize>().ok())
        });

        // Смена слоя: всё, что держал ремап прежнего слоя, обязательно
        // отпускаем — источник может быть не замаплен в новом слое, и
        // edge-отпускание до него уже не дойдёт (аудит P1).
        let active_name = self.layer_stack.current();
        if active_name != self.prev_layer {
            release_owner(&mut self.key_owners, Owner::Layer, &mut released_keys);
            release_owner(&mut self.mouse_owners, Owner::Layer, &mut released_mouse);
            release_owner(&mut self.key_owners, Owner::Radial, &mut released_keys);
            release_owner(&mut self.mouse_owners, Owner::Radial, &mut released_mouse);
            self.radial = None;
            self.radial_pulse = None;
            self.toggle_latched = [false; N];
            self.turbo_on = [false; N];
            self.turbo_last_flip = [0; N];
            self.pulse_until = [0; N];
            self.prev_effective = [false; N];
            self.prev_layer = active_name.to_string();
        }
        let layer_opt = self
            .profile
            .layers
            .iter()
            .find(|l| l.name == active_name)
            .or_else(|| self.profile.layers.first());

        let mut out_buttons = input.buttons;
        // Отложенное срабатывание radial: метод требует &mut self,
        // а внутри цикла слой заимствован из self.profile.
        let mut radial_fire = false;
        if let Some(layer) = layer_opt {
            // Двухфазный ремап: сначала убираем все замапленные источники,
            // иначе swap A<->B сломается — цель первой записи будет удалена
            // при обработке второй (тест swap_a_b).
            for (name, flag) in ALL_BUTTONS {
                if layer.map.contains_key(name) {
                    out_buttons.remove(flag);
                }
            }
            for (i, (name, flag)) in ALL_BUTTONS.iter().enumerate() {
                let pressed = input.buttons.contains(*flag);
                let was_pressed = self.prev_buttons.contains(*flag);
                let Some(action) = layer.map.get(*name) else {
                    continue;
                };
                // Активатор (Фаза 4): не-Start активаторы дают импульс,
                // который превращается в виртуальное нажатие на 50 мс.
                let mut eff_pressed = pressed;
                let mut eff_was = was_pressed;
                if let Some(cfg) = layer.activators.get(*name) {
                    if cfg.kind != ActivatorKind::Start {
                        let slot = &mut self.activators[i];
                        if slot.as_ref().map(|a| a.config() != *cfg).unwrap_or(true) {
                            *slot = Some(Activator::new(*cfg));
                        }
                        let fired = slot
                            .as_mut()
                            .map(|activator| activator.update(pressed, now_ms))
                            .unwrap_or(false);
                        if fired {
                            self.pulse_until[i] = now_ms + 50;
                        }
                        eff_pressed =
                            fired || (self.pulse_until[i] != 0 && now_ms < self.pulse_until[i]);
                        eff_was = self.prev_effective[i];
                        self.prev_effective[i] = eff_pressed;
                    }
                }
                match action {
                    Action::Button { code } => {
                        if code.eq_ignore_ascii_case("none")
                            || code.eq_ignore_ascii_case("mute")
                            || code.is_empty()
                        {
                        } else if let Some(target) = parse_button(code) {
                            if eff_pressed {
                                out_buttons.insert(target);
                            }
                        }
                    }
                    Action::Key { code } => {
                        if eff_pressed && !eff_was {
                            press_held(&mut self.key_owners, code, Owner::Layer, &mut pressed_keys);
                        } else if !eff_pressed && eff_was {
                            release_held(
                                &mut self.key_owners,
                                code,
                                Owner::Layer,
                                &mut released_keys,
                            );
                        }
                    }
                    Action::MouseButton { button } => {
                        if eff_pressed && !eff_was {
                            press_held(
                                &mut self.mouse_owners,
                                button,
                                Owner::Layer,
                                &mut pressed_mouse,
                            );
                        } else if !eff_pressed && eff_was {
                            release_held(
                                &mut self.mouse_owners,
                                button,
                                Owner::Layer,
                                &mut released_mouse,
                            );
                        }
                    }
                    Action::Turbo { code, rate_hz } => {
                        let rate = (*rate_hz).clamp(1, 50) as u64;
                        let half = (1000 / rate / 2).max(1);
                        if pressed && !was_pressed {
                            self.turbo_on[i] = true;
                            self.turbo_last_flip[i] = now_ms;
                        }
                        if pressed {
                            if now_ms.saturating_sub(self.turbo_last_flip[i]) >= half {
                                self.turbo_on[i] = !self.turbo_on[i];
                                self.turbo_last_flip[i] = now_ms;
                            }
                            if self.turbo_on[i] {
                                if let Some(target) = parse_button(code) {
                                    out_buttons.insert(target);
                                } else if code.starts_with("KEY_") {
                                    press_held(
                                        &mut self.key_owners,
                                        code,
                                        Owner::Layer,
                                        &mut pressed_keys,
                                    );
                                }
                            } else if code.starts_with("KEY_") {
                                release_held(
                                    &mut self.key_owners,
                                    code,
                                    Owner::Layer,
                                    &mut released_keys,
                                );
                            }
                        } else {
                            if code.starts_with("KEY_") {
                                release_held(
                                    &mut self.key_owners,
                                    code,
                                    Owner::Layer,
                                    &mut released_keys,
                                );
                            }
                            self.turbo_on[i] = false;
                            self.turbo_last_flip[i] = 0;
                        }
                    }
                    Action::Toggle { code } => {
                        if pressed && !was_pressed {
                            self.toggle_latched[i] = !self.toggle_latched[i];
                            if code.starts_with("KEY_") {
                                if self.toggle_latched[i] {
                                    press_held(
                                        &mut self.key_owners,
                                        code,
                                        Owner::Layer,
                                        &mut pressed_keys,
                                    );
                                } else {
                                    release_held(
                                        &mut self.key_owners,
                                        code,
                                        Owner::Layer,
                                        &mut released_keys,
                                    );
                                }
                            }
                        }
                        if self.toggle_latched[i] {
                            if let Some(target) = parse_button(code) {
                                out_buttons.insert(target);
                            }
                        }
                    }
                    Action::Shift { .. } => {}
                    Action::GyroToggle => {
                        if eff_pressed && !eff_was {
                            self.gyro_master_on =
                                Some(!self.gyro_master_on.unwrap_or(self.profile.gyro.enabled));
                        }
                    }
                    Action::GyroOn => {
                        if eff_pressed && !eff_was {
                            self.gyro_master_on = Some(true);
                        }
                    }
                    Action::GyroOff => {
                        if eff_pressed && !eff_was {
                            self.gyro_master_on = Some(false);
                        }
                    }
                    Action::Chord { targets } => {
                        // Комбо: одновременное нажатие всех целей, пока
                        // источник зажат. Клавиши/мышь — по краям через
                        // владельцев, кнопки пада — покадрово в out_buttons.
                        for t in targets {
                            if let Some(code) = t.strip_prefix("key:") {
                                if eff_pressed && !eff_was {
                                    press_held(
                                        &mut self.key_owners,
                                        code,
                                        Owner::Layer,
                                        &mut pressed_keys,
                                    );
                                } else if !eff_pressed && eff_was {
                                    release_held(
                                        &mut self.key_owners,
                                        code,
                                        Owner::Layer,
                                        &mut released_keys,
                                    );
                                }
                            } else if let Some(code) = t.strip_prefix("button:") {
                                if eff_pressed {
                                    if let Some(flag) = parse_button(code) {
                                        out_buttons.insert(flag);
                                    }
                                }
                            } else if let Some(btn) = t.strip_prefix("mouse:") {
                                if eff_pressed && !eff_was {
                                    press_held(
                                        &mut self.mouse_owners,
                                        btn,
                                        Owner::Layer,
                                        &mut pressed_mouse,
                                    );
                                } else if !eff_pressed && eff_was {
                                    release_held(
                                        &mut self.mouse_owners,
                                        btn,
                                        Owner::Layer,
                                        &mut released_mouse,
                                    );
                                }
                            }
                        }
                    }
                    Action::Radial { menu } => {
                        // Radial-меню (4b): открыто, пока зажата кнопка-
                        // источник; сектор — отклонение правого стика;
                        // при отпускании действие сектора — импульс.
                        if eff_pressed
                            && !eff_was
                            && self.profile.radial_menus.iter().any(|m| &m.name == menu)
                        {
                            self.radial = Some(RadialOpen {
                                menu: menu.clone(),
                                source: i,
                                selected: None,
                            });
                        }
                        if eff_pressed {
                            if let Some(open) = self.radial.as_mut() {
                                let count = self
                                    .profile
                                    .radial_menus
                                    .iter()
                                    .find(|m| m.name == *menu)
                                    .map(|m| m.sectors.len())
                                    .unwrap_or(0);
                                open.selected = sector_from_stick(
                                    input.rx as f32 / 32768.0,
                                    input.ry as f32 / 32768.0,
                                    count,
                                );
                            }
                        } else if eff_was && self.radial.as_ref().map(|open| open.source) == Some(i)
                        {
                            radial_fire = true;
                        }
                    }
                    Action::Combo { name } => {
                        if eff_pressed && !eff_was {
                            if let Some(idx) =
                                self.profile.combos.iter().position(|c| &c.name == name)
                            {
                                let slot = &mut self.combo_players[idx];
                                if slot.is_none() {
                                    *slot =
                                        Some(ComboPlayer::new(self.profile.combos[idx].clone()));
                                }
                                if let Some(player) = slot.as_mut() {
                                    if !player.is_running() {
                                        player.start(now_ms);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Radial (4b): отпускание кнопки-источника запускает действие
        // выбранного сектора импульсом RADIAL_PULSE_MS. Импульс держит
        // цель (клавиша/мышь — через владельца Radial, кнопка пада —
        // покадрово в out_buttons) и отпускает её по дедлайну.
        if radial_fire {
            self.fire_radial(now_ms);
        }
        if let Some(pulse) = self.radial_pulse.take() {
            if now_ms < pulse.until {
                match crate::profile::parse_target(&pulse.target) {
                    Some(("key", code)) => {
                        press_held(&mut self.key_owners, code, Owner::Radial, &mut pressed_keys)
                    }
                    Some(("mouse", button)) => press_held(
                        &mut self.mouse_owners,
                        button,
                        Owner::Radial,
                        &mut pressed_mouse,
                    ),
                    Some(("button", name)) => {
                        if let Some(flag) = parse_button(name) {
                            out_buttons.insert(flag);
                        }
                    }
                    _ => {}
                }
                self.radial_pulse = Some(pulse);
            } else {
                release_owner(&mut self.key_owners, Owner::Radial, &mut released_keys);
                release_owner(&mut self.mouse_owners, Owner::Radial, &mut released_mouse);
            }
        }

        // Комбо (p4-3): плееры обновляются каждый кадр, их события
        // применяются поверх обычного ремапа. Завершившееся комбо
        // отпускает свои клавиши/кнопки мыши, даже если шагов release
        // в нём не было — залипание недопустимо.
        for idx in 0..self.combo_players.len() {
            let Some(player) = self.combo_players[idx].as_mut() else {
                continue;
            };
            let events = player.update(now_ms);
            let running = player.is_running();
            for ev in events {
                match ev {
                    ComboEvent::PressButton { code } => {
                        if let Some(flag) = parse_button(&code) {
                            out_buttons.insert(flag);
                        }
                    }
                    ComboEvent::ReleaseButton { code } => {
                        if let Some(flag) = parse_button(&code) {
                            out_buttons.remove(flag);
                        }
                    }
                    ComboEvent::PressKey { code } => {
                        press_held(
                            &mut self.key_owners,
                            &code,
                            Owner::Combo(idx),
                            &mut pressed_keys,
                        );
                    }
                    ComboEvent::ReleaseKey { code } => {
                        release_held(
                            &mut self.key_owners,
                            &code,
                            Owner::Combo(idx),
                            &mut released_keys,
                        );
                    }
                    ComboEvent::PressMouse { button } => {
                        press_held(
                            &mut self.mouse_owners,
                            &button,
                            Owner::Combo(idx),
                            &mut pressed_mouse,
                        );
                    }
                    ComboEvent::ReleaseMouse { button } => {
                        release_held(
                            &mut self.mouse_owners,
                            &button,
                            Owner::Combo(idx),
                            &mut released_mouse,
                        );
                    }
                    ComboEvent::Stick { side, x, y } => {
                        self.combo_stick[side.index()] = Some((idx, x, y));
                    }
                    ComboEvent::Trigger { side, value } => {
                        self.combo_trigger[side.index()] = Some((idx, value));
                    }
                    ComboEvent::Rumble {
                        left,
                        right,
                        left_trigger,
                        right_trigger,
                        duration_ms,
                    } => {
                        rumble_events.push(RumbleEvent {
                            left,
                            right,
                            left_trigger,
                            right_trigger,
                            duration_ms,
                        });
                    }
                }
            }
            if !running {
                release_owner(&mut self.key_owners, Owner::Combo(idx), &mut released_keys);
                release_owner(
                    &mut self.mouse_owners,
                    Owner::Combo(idx),
                    &mut released_mouse,
                );
                // Снимаем аналоговые переопределения этого комбо.
                for s in 0..2 {
                    if self.combo_stick[s]
                        .map(|(o, _, _)| o == idx)
                        .unwrap_or(false)
                    {
                        self.combo_stick[s] = None;
                    }
                    if self.combo_trigger[s]
                        .map(|(o, _)| o == idx)
                        .unwrap_or(false)
                    {
                        self.combo_trigger[s] = None;
                    }
                }
                self.combo_players[idx] = None;
            }
        }

        // Зоны стиков/триггеров (p4-4): величина по сырому вводу, до
        // deadzone и кривой. Вход в зону = нажатие маппингов, выход =
        // отпускание. Владелец — глобальный индекс зоны; повторные
        // press/release отсекаются владельцами без аллокаций.
        let stick_mag = |x: i16, y: i16| -> f32 {
            ((x as f32 / 32768.0).powi(2) + (y as f32 / 32768.0).powi(2))
                .sqrt()
                .clamp(0.0, 1.0)
        };
        let mags = [
            stick_mag(input.lx, input.ly),
            stick_mag(input.rx, input.ry),
            input.lt as f32 / 255.0,
            input.rt as f32 / 255.0,
        ];
        let stick_xy = [
            (input.lx as f32 / 32768.0, input.ly as f32 / 32768.0),
            (input.rx as f32 / 32768.0, input.ry as f32 / 32768.0),
            (0.0, 0.0),
            (0.0, 0.0),
        ];
        let zone_lists = [
            &self.profile.analog.left_stick.zones,
            &self.profile.analog.right_stick.zones,
            &self.profile.analog.left_trigger.zones,
            &self.profile.analog.right_trigger.zones,
        ];
        let mut zone_idx = 0usize;
        for (src, zones) in zone_lists.iter().enumerate() {
            for zone in zones.iter() {
                // Стики — с учётом направления отклонения, триггеры — только величина.
                let active = if src < 2 {
                    zone.contains_directional(mags[src], stick_xy[src].0, stick_xy[src].1)
                } else {
                    zone.contains(mags[src])
                };
                let owner = Owner::Zone(zone_idx);
                for (map_idx, mapping) in zone.mappings.iter().enumerate() {
                    // Повтор по времени — только через назначение Turbo:
                    // `turbo:<rate_hz>:<key|button|mouse>:<код>`, например
                    // `turbo:10:mouse:BTN_WHEEL_UP`. Прямого таймера в зоне нет.
                    if let Some(rest) = mapping.strip_prefix("turbo:") {
                        if let Some((rate_s, inner)) = rest.split_once(':') {
                            if let Ok(rate) = rate_s.parse::<u32>() {
                                let rate = rate.clamp(1, 50) as u64;
                                let half = (1000 / rate / 2).max(1);
                                let (mut on, mut last) = self
                                    .zone_turbo
                                    .get(&(zone_idx, map_idx))
                                    .copied()
                                    .unwrap_or((false, u64::MAX));
                                if active {
                                    if last == u64::MAX {
                                        on = true;
                                        last = now_ms;
                                    } else if now_ms.saturating_sub(last) >= half {
                                        on = !on;
                                        last = now_ms;
                                    }
                                } else {
                                    on = false;
                                    last = u64::MAX;
                                }
                                self.zone_turbo.insert((zone_idx, map_idx), (on, last));
                                let on = on && active;
                                if let Some(code) = inner.strip_prefix("key:") {
                                    if on {
                                        press_held(
                                            &mut self.key_owners,
                                            code,
                                            owner,
                                            &mut pressed_keys,
                                        );
                                    } else {
                                        release_held(
                                            &mut self.key_owners,
                                            code,
                                            owner,
                                            &mut released_keys,
                                        );
                                    }
                                } else if let Some(code) = inner.strip_prefix("button:") {
                                    if on {
                                        if let Some(flag) = parse_button(code) {
                                            out_buttons.insert(flag);
                                        }
                                    }
                                } else if let Some(btn) = inner.strip_prefix("mouse:") {
                                    if on {
                                        press_held(
                                            &mut self.mouse_owners,
                                            btn,
                                            owner,
                                            &mut pressed_mouse,
                                        );
                                    } else {
                                        release_held(
                                            &mut self.mouse_owners,
                                            btn,
                                            owner,
                                            &mut released_mouse,
                                        );
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    if let Some(code) = mapping.strip_prefix("key:") {
                        if active {
                            press_held(&mut self.key_owners, code, owner, &mut pressed_keys);
                        } else {
                            release_held(&mut self.key_owners, code, owner, &mut released_keys);
                        }
                    } else if let Some(code) = mapping.strip_prefix("button:") {
                        // Кнопки пада живут в покадровом out_buttons:
                        // вставляем каждый кадр, пока зона активна.
                        if active {
                            if let Some(flag) = parse_button(code) {
                                out_buttons.insert(flag);
                            }
                        }
                    } else if let Some(btn) = mapping.strip_prefix("mouse:") {
                        if active {
                            press_held(&mut self.mouse_owners, btn, owner, &mut pressed_mouse);
                        } else {
                            release_held(&mut self.mouse_owners, btn, owner, &mut released_mouse);
                        }
                    }
                }
                zone_idx += 1;
            }
        }

        // Gyro (p4-5): режимы активации — всегда / пока зажата /
        // переключение нажатием (Toggle — по фронту кнопки-активатора).
        // Без кнопки — всегда. Настройки берём по ссылке, без клона.
        self.prev_now_ms = Some(now_ms);
        let gyro_settings = &self.profile.gyro;
        let gyro_active = match &gyro_settings.activation_button {
            None => true,
            Some(name) => {
                let held = parse_button(name)
                    .map(|flag| input.buttons.contains(flag))
                    .unwrap_or(false);
                match gyro_settings.activation_mode {
                    GyroActivationMode::Always => true,
                    GyroActivationMode::Toggle => {
                        if held && !self.prev_gyro_activation_held {
                            self.gyro_toggle_on = !self.gyro_toggle_on;
                        }
                        self.prev_gyro_activation_held = held;
                        self.gyro_toggle_on
                    }
                    GyroActivationMode::Hold => {
                        self.prev_gyro_activation_held = held;
                        held != gyro_settings.activation_invert
                    }
                }
            }
        };
        let gyro_active = gyro_active && self.gyro_master_on != Some(false);
        // Главный выключатель из маппинга (GyroToggle/GyroOn/GyroOff)
        // — поверх gyro.enabled профиля: GyroOn при enabled=false
        // должен включать и gyro-aim, а не только passthrough pad.gyro.
        let mut effective_gyro = gyro_settings.clone();
        effective_gyro.enabled = self.gyro_master_on.unwrap_or(gyro_settings.enabled);
        let gyro_out =
            self.gyro_processor
                .process(&effective_gyro, input.gyro, dt_ms, now_ms, gyro_active);
        let mut mouse_move = (gyro_out.mouse_dx, gyro_out.mouse_dy);
        if let Some((sx, sy)) = gyro_out.stick {
            pad.rx = sx;
            pad.ry = sy;
        }
        // Stick→mouse (p4-6): скорость курсора от обработанных стиков,
        // суммируется с движением от gyro.
        let stick_mouse_settings = self.profile.stick_to_mouse;
        let (sdx, sdy) = self.stick_mouse_processor.process(
            &stick_mouse_settings,
            pad.lx,
            pad.ly,
            pad.rx,
            pad.ry,
            dt_ms,
        );
        mouse_move.0 = mouse_move.0.saturating_add(sdx);
        mouse_move.1 = mouse_move.1.saturating_add(sdy);
        // Mouse→stick (p4-6): накопленные дельты физической мыши
        // двигают виртуальный стик-цель поверх остальных источников.
        let (mdx, mdy) = std::mem::take(&mut self.pending_mouse_delta);
        let mouse_stick_settings = self.profile.mouse_to_stick;
        if mouse_stick_settings.enabled {
            let (mx, my) =
                self.mouse_stick_processor
                    .process(&mouse_stick_settings, mdx, mdy, dt_ms);
            match mouse_stick_settings.target {
                StickSide::Left => {
                    pad.lx = mx;
                    pad.ly = my;
                }
                StickSide::Right => {
                    pad.rx = mx;
                    pad.ry = my;
                }
            }
        }
        if gyro_settings.virtual_gyro.enabled {
            pad.gyro = virtual_gyro(&gyro_settings.virtual_gyro, pad.lx, pad.ly, pad.rx, pad.ry);
        }
        if gyro_settings.invert_z {
            pad.gyro[2] = -pad.gyro[2];
        }
        if self.gyro_master_on == Some(false) {
            pad.gyro = [0.0; 3];
        }

        // Собираем события из списков кодов (аллокации только здесь,
        // в моменты реальных нажатий/отпусканий).
        for code in pressed_keys {
            key_events.push(KeyEvent {
                code,
                pressed: true,
            });
        }
        for code in released_keys {
            key_events.push(KeyEvent {
                code,
                pressed: false,
            });
        }
        for button in pressed_mouse {
            mouse_events.push(MouseEvent {
                button,
                pressed: true,
            });
        }
        for button in released_mouse {
            mouse_events.push(MouseEvent {
                button,
                pressed: false,
            });
        }

        // Аналоговые переопределения комбо-макросов поверх ввода.
        if let Some((_, x, y)) = self.combo_stick[0] {
            pad.lx = x;
            pad.ly = y;
        }
        if let Some((_, x, y)) = self.combo_stick[1] {
            pad.rx = x;
            pad.ry = y;
        }
        if let Some((_, v)) = self.combo_trigger[0] {
            pad.lt = v;
        }
        if let Some((_, v)) = self.combo_trigger[1] {
            pad.rt = v;
        }

        pad.buttons = out_buttons;
        // Выходной hat — из ремапленных DPAD-флагов: замапленная крестовина
        // больше не даёт hat в игру, а кнопка, замапленная в DPAD, даёт.
        pad.hat = Hat::from_buttons(out_buttons);
        self.prev_buttons = input.buttons;
        // Снимок открытого меню для оверлея: имя, подписи секторов и
        // текущий выбор (None — стик в мёртвой зоне).
        let radial_menu = self.radial.as_ref().map(|open| RadialSnapshot {
            name: open.menu.clone(),
            labels: self
                .profile
                .radial_menus
                .iter()
                .find(|m| m.name == open.menu)
                .map(|m| m.sectors.iter().map(|s| s.label.clone()).collect())
                .unwrap_or_default(),
            selected: open.selected,
        });
        EngineOutput {
            pad,
            key_events,
            mouse_events,
            rumble_events,
            mouse_move,
            active_layer: self.layer_stack.current().to_string(),
            slot_request,
            shortcut_action,
            radial_menu,
            gyro_on: self.gyro_master_on.unwrap_or(self.profile.gyro.enabled),
        }
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "default".into(),
            device: "vader4pro".into(),
            output_device: "xinput".into(),
            layers: vec![crate::profile::Layer {
                name: "base".into(),
                map: Default::default(),
                activators: Default::default(),
            }],
            analog: Default::default(),
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            radial_menus: Default::default(),
            gyro: Default::default(),
            stick_to_mouse: Default::default(),
            mouse_to_stick: Default::default(),
            rumble_level: 100,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Layer;
    use std::collections::BTreeMap;

    fn profile_with(map: BTreeMap<String, Action>) -> Profile {
        Profile {
            name: "test".into(),
            device: "vader4pro".into(),
            output_device: "xinput".into(),
            layers: vec![Layer {
                name: "base".into(),
                map,
                activators: Default::default(),
            }],
            analog: Default::default(),
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            radial_menus: Default::default(),
            gyro: Default::default(),
            stick_to_mouse: Default::default(),
            mouse_to_stick: Default::default(),
            rumble_level: 100,
        }
    }

    fn state(buttons: Buttons) -> DeviceState {
        DeviceState {
            buttons,
            ..DeviceState::default()
        }
    }

    #[test]
    fn swap_a_b() {
        let mut map = BTreeMap::new();
        map.insert("A".into(), Action::Button { code: "B".into() });
        map.insert("B".into(), Action::Button { code: "A".into() });
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::A), 0);
        assert!(out.pad.buttons.contains(Buttons::B));
        assert!(!out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::B), 10);
        assert!(out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn mute_m1() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Button {
                code: "none".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        assert!(!out.pad.buttons.contains(Buttons::M1));
    }

    #[test]
    fn key_press_release_edges() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_LEFTSHIFT".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::M1), 10);
        assert!(out.key_events.is_empty());
        let out = e.process(&state(Buttons::empty()), 20);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn turbo_toggles_at_rate() {
        let mut map = BTreeMap::new();
        map.insert(
            "M2".into(),
            Action::Turbo {
                code: "BTN_SOUTH".into(),
                rate_hz: 10,
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M2), 0);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::M2), 60);
        assert!(!out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::M2), 120);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 130);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn toggle_latches() {
        let mut map = BTreeMap::new();
        map.insert(
            "M2".into(),
            Action::Toggle {
                code: "BTN_SOUTH".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M2), 0);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 10);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::M2), 20);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn mouse_button_mapping() {
        let mut map = BTreeMap::new();
        map.insert(
            "M3".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M3), 0);
        assert_eq!(out.mouse_events.len(), 1);
        assert!(out.mouse_events[0].pressed);
    }

    #[test]
    fn chord_presses_all_targets_together() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Chord {
                targets: vec![
                    "key:KEY_LEFTCTRL".into(),
                    "key:KEY_C".into(),
                    "button:A".into(),
                    "mouse:BTN_LEFT".into(),
                ],
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        // Две клавиши и кнопка мыши нажаты одновременно, кнопка пада в выходе.
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events.iter().all(|k| k.pressed));
        assert_eq!(out.mouse_events.len(), 1);
        assert!(out.mouse_events[0].pressed);
        assert!(out.pad.buttons.contains(Buttons::A));
        // Удержание — без повторных событий.
        let out = e.process(&state(Buttons::M1), 10);
        assert!(out.key_events.is_empty());
        assert!(out.mouse_events.is_empty());
        assert!(out.pad.buttons.contains(Buttons::A));
        // Отпускание — все цели отпущены.
        let out = e.process(&state(Buttons::empty()), 20);
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events.iter().all(|k| !k.pressed));
        assert_eq!(out.mouse_events.len(), 1);
        assert!(!out.mouse_events[0].pressed);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn chord_released_on_profile_change() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Chord {
                targets: vec!["key:KEY_A".into(), "key:KEY_B".into()],
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 2);
        // Смена профиля отпускает зажатые цели комбо (без залипания).
        let batch = e.set_profile(profile_with(BTreeMap::new()));
        assert_eq!(batch.key_events.len(), 2);
        assert!(batch.key_events.iter().all(|k| !k.pressed));
    }

    #[test]
    fn combo_analog_steps_override_pad_then_release() {
        use crate::combos::{Combo, ComboStep, Side};
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Combo {
                name: "move".into(),
            },
        );
        let mut p = profile_with(map);
        p.combos.push(Combo {
            name: "move".into(),
            steps: vec![
                ComboStep::Stick {
                    side: Side::Left,
                    x: 20000,
                    y: -10000,
                },
                ComboStep::Trigger {
                    side: Side::Right,
                    value: 200,
                },
                ComboStep::Pause { ms: 100 },
            ],
            repeat: 1,
        });
        let mut e = Engine::new(p);
        // Макрос стартовал: аналог переопределён поверх ввода.
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.pad.lx, 20000);
        assert_eq!(out.pad.ly, -10000);
        assert_eq!(out.pad.rt, 200);
        // Во время паузы положение держится, даже если ввод нулевой.
        let out = e.process(&state(Buttons::empty()), 50);
        assert_eq!(out.pad.lx, 20000);
        assert_eq!(out.pad.rt, 200);
        // Макрос завершён — переопределение снято, ввод снова проходит.
        let out = e.process(&state(Buttons::empty()), 100);
        assert_eq!(out.pad.lx, 0);
        assert_eq!(out.pad.rt, 0);
    }

    fn profile_with_activator(
        map: BTreeMap<String, Action>,
        source: &str,
        cfg: crate::activators::ActivatorConfig,
    ) -> Profile {
        let mut p = profile_with(map);
        p.layers[0].activators.insert(source.into(), cfg);
        p
    }

    #[test]
    fn double_activator_emits_key_pulse() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        let p = profile_with_activator(
            map,
            "M1",
            crate::activators::ActivatorConfig {
                kind: crate::activators::ActivatorKind::Double,
                window_ms: 300,
                long_ms: 500,
            },
        );
        let mut e = Engine::new(p);
        assert!(e.process(&state(Buttons::M1), 0).key_events.is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 10)
            .key_events
            .is_empty());
        let out = e.process(&state(Buttons::M1), 100);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        assert!(e.process(&state(Buttons::M1), 120).key_events.is_empty());
        let out = e.process(&state(Buttons::empty()), 160);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn single_activator_waits_for_window() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        let p = profile_with_activator(
            map,
            "M1",
            crate::activators::ActivatorConfig {
                kind: crate::activators::ActivatorKind::Single,
                window_ms: 300,
                long_ms: 500,
            },
        );
        let mut e = Engine::new(p);
        assert!(e.process(&state(Buttons::M1), 0).key_events.is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 50)
            .key_events
            .is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 349)
            .key_events
            .is_empty());
        let out = e.process(&state(Buttons::empty()), 350);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 410);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn long_activator_emits_button_pulse() {
        let mut map = BTreeMap::new();
        map.insert(
            "M2".into(),
            Action::Button {
                code: "BTN_SOUTH".into(),
            },
        );
        let p = profile_with_activator(
            map,
            "M2",
            crate::activators::ActivatorConfig {
                kind: crate::activators::ActivatorKind::Long,
                window_ms: 300,
                long_ms: 500,
            },
        );
        let mut e = Engine::new(p);
        assert!(!e
            .process(&state(Buttons::M2), 0)
            .pad
            .buttons
            .contains(Buttons::A));
        assert!(!e
            .process(&state(Buttons::M2), 499)
            .pad
            .buttons
            .contains(Buttons::A));
        assert!(e
            .process(&state(Buttons::M2), 500)
            .pad
            .buttons
            .contains(Buttons::A));
        assert!(!e
            .process(&state(Buttons::M2), 560)
            .pad
            .buttons
            .contains(Buttons::A));
    }

    fn two_layer_profile() -> Profile {
        let mut base_map = BTreeMap::new();
        base_map.insert(
            "M1".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let mut aim_map = BTreeMap::new();
        aim_map.insert(
            "A".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        Profile {
            name: "test".into(),
            device: "vader4pro".into(),
            output_device: "xinput".into(),
            layers: vec![
                Layer {
                    name: "base".into(),
                    map: base_map,
                    activators: Default::default(),
                },
                Layer {
                    name: "aim".into(),
                    map: aim_map,
                    activators: Default::default(),
                },
            ],
            analog: Default::default(),
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            radial_menus: Default::default(),
            gyro: Default::default(),
            stick_to_mouse: Default::default(),
            mouse_to_stick: Default::default(),
            rumble_level: 100,
        }
    }

    #[test]
    fn shift_layer_activates_while_held() {
        let p = two_layer_profile();
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::M1 | Buttons::A), 0);
        assert_eq!(out.active_layer, "aim");
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        let out = e.process(&state(Buttons::A), 10);
        assert_eq!(out.active_layer, "base");
        // Возврат в base обязан отпустить клавишу, зажатую в aim-слое:
        // в base кнопка A не замаплена, edge-отпускание до неё не дойдёт.
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn layer_change_releases_held_key_of_unmapped_source() {
        // Баг аудита P1: M1->KEY_R в base; C->Shift aim (без M1).
        // Зажали M1, затем C — KEY_R обязан отпуститься при входе в aim.
        let mut base_map = BTreeMap::new();
        base_map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        base_map.insert(
            "C".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let p = Profile {
            layers: vec![
                Layer {
                    name: "base".into(),
                    map: base_map,
                    activators: Default::default(),
                },
                Layer {
                    name: "aim".into(),
                    map: Default::default(),
                    activators: Default::default(),
                },
            ],
            ..profile_with(BTreeMap::new())
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::M1 | Buttons::C), 10);
        assert_eq!(out.active_layer, "aim");
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(!out.key_events[0].pressed);
        // Отпускание M1 в aim-слое не создаёт фантомных событий.
        let out = e.process(&state(Buttons::C), 20);
        assert!(out.key_events.is_empty());
        // Возврат в base с отпущенной M1 — тоже без событий.
        let out = e.process(&state(Buttons::empty()), 30);
        assert!(out.key_events.is_empty());
    }

    #[test]
    fn profile_swap_drains_held_keys_and_mouse() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        map.insert(
            "M3".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        e.process(&state(Buttons::M1 | Buttons::M3), 0);
        let batch = e.set_profile(profile_with(BTreeMap::new()));
        assert_eq!(batch.key_events.len(), 1);
        assert_eq!(batch.key_events[0].code, "KEY_R");
        assert!(!batch.key_events[0].pressed);
        assert_eq!(batch.mouse_events.len(), 1);
        assert_eq!(batch.mouse_events[0].button, "BTN_LEFT");
        assert!(!batch.mouse_events[0].pressed);
        // После замены состояния нет: кадры пусты.
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.key_events.is_empty());
        assert!(out.mouse_events.is_empty());
    }

    #[test]
    fn release_held_drains_without_profile_reset() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        e.process(&state(Buttons::M1), 0);
        let batch = e.release_held();
        assert_eq!(batch.key_events.len(), 1);
        assert_eq!(batch.key_events[0].code, "KEY_R");
        assert!(!batch.key_events[0].pressed);
        assert!(batch.mouse_events.is_empty());
        // Профиль не сброшен: физическое отпускание M1 не даёт фантомных
        // событий, а новое нажатие снова нажимает KEY_R.
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.key_events.is_empty());
        let out = e.process(&state(Buttons::M1), 32);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(out.key_events[0].pressed);
    }

    #[test]
    fn shared_key_held_by_zone_and_layer_releases_once() {
        // KEY_W держат и зона левого стика, и ремап M1: отпускание
        // одного владельца не гасит код, пока держит второй.
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_W".into(),
            },
        );
        let mut p = profile_with(map);
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.2,
            max: 0.7,
            mappings: vec!["key:KEY_W".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::M1);
        s.lx = 20000;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Отпустили M1 — зона ещё держит KEY_W.
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        let out = e.process(&s, 16);
        assert!(out.key_events.is_empty());
        // Вышли из зоны — теперь KEY_W отпускается.
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_W");
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn combo_finish_releases_unreleased_key() {
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::Combo { name: "c".into() });
        let combo = crate::combos::Combo {
            name: "c".into(),
            steps: vec![crate::combos::ComboStep::PressKey {
                code: "KEY_R".into(),
            }],
            repeat: 1,
        };
        let mut p = profile_with(map);
        p.combos.push(combo);
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        // Комбо из одного PressKey завершается в том же кадре и обязано
        // отпустить клавишу (press+release), а не оставить её залипшей.
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events[0].pressed);
        assert_eq!(out.key_events[1].code, "KEY_R");
        assert!(!out.key_events[1].pressed);
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.key_events.is_empty());
    }

    #[test]
    fn shortcut_requests_slot() {
        let mut p = profile_with(BTreeMap::new());
        p.shortcuts.push(crate::layers::Shortcut {
            buttons: vec!["LB".into(), "RB".into()],
            action: "slot:2".into(),
        });
        let mut e = Engine::new(p);
        assert_eq!(e.process(&state(Buttons::LB), 0).slot_request, None);
        let out = e.process(&state(Buttons::LB | Buttons::RB), 10);
        assert_eq!(out.slot_request, Some(2));
        assert_eq!(
            e.process(&state(Buttons::LB | Buttons::RB), 20)
                .slot_request,
            None
        );
    }

    #[test]
    fn slot_hotkey_requests_slot() {
        let mut p = profile_with(BTreeMap::new());
        p.slot_hotkeys.push(crate::layers::SlotHotkey {
            slot: 3,
            buttons: vec!["START".into(), "BACK".into()],
        });
        let mut e = Engine::new(p);
        assert_eq!(e.process(&state(Buttons::START), 0).slot_request, None);
        let out = e.process(&state(Buttons::START | Buttons::BACK), 10);
        assert_eq!(out.slot_request, Some(3));
    }

    fn profile_with_combo(map: BTreeMap<String, Action>, combo: crate::combos::Combo) -> Profile {
        let mut p = profile_with(map);
        p.combos.push(combo);
        p
    }

    #[test]
    fn combo_plays_key_sequence_with_pause() {
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::Combo { name: "ult".into() });
        let combo = crate::combos::Combo {
            name: "ult".into(),
            steps: vec![
                crate::combos::ComboStep::PressKey {
                    code: "KEY_R".into(),
                },
                crate::combos::ComboStep::Pause { ms: 100 },
                crate::combos::ComboStep::ReleaseKey {
                    code: "KEY_R".into(),
                },
            ],
            repeat: 1,
        };
        let p = profile_with_combo(map, combo);
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        assert!(e
            .process(&state(Buttons::empty()), 50)
            .key_events
            .is_empty());
        let out = e.process(&state(Buttons::empty()), 100);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn combo_rumble_event_reaches_output() {
        let mut map = BTreeMap::new();
        map.insert("M2".into(), Action::Combo { name: "hit".into() });
        let combo = crate::combos::Combo {
            name: "hit".into(),
            steps: vec![
                crate::combos::ComboStep::Rumble {
                    left: 200,
                    right: 100,
                    left_trigger: 0,
                    right_trigger: 0,
                    duration_ms: 50,
                },
                crate::combos::ComboStep::PressButton { code: "A".into() },
            ],
            repeat: 1,
        };
        let mut e = Engine::new(profile_with_combo(map, combo));
        let out = e.process(&state(Buttons::M2), 0);
        assert_eq!(out.rumble_events.len(), 1);
        assert_eq!(out.rumble_events[0].left, 200);
        assert!(!out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 50);
        assert!(out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn stick_zone_presses_and_releases_key() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.2,
            max: 0.7,
            mappings: vec!["key:KEY_W".into(), "button:A".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        assert!(out.pad.buttons.contains(Buttons::A));
        assert!(e.process(&s, 16).key_events.is_empty());
        s.lx = 30000;
        let out = e.process(&s, 32);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn directional_stick_zone_only_fires_in_its_direction() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "scroll-up".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["key:KEY_W".into()],
            direction: crate::analog::ZoneDirection::Up,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        // Отклонение вправо той же величины — зона «вверх» молчит.
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        assert!(e.process(&s, 0).key_events.is_empty());
        // Отклонение вверх — срабатывает.
        let mut s = state(Buttons::empty());
        s.ly = -20000;
        let out = e.process(&s, 16);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Возврат в центр — отпускание.
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn wheel_zone_turbo_clicks_while_stick_held() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.right_stick.zones = vec![crate::analog::AnalogZone {
            name: "scroll".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["turbo:10:mouse:BTN_WHEEL_UP".into()],
            direction: crate::analog::ZoneDirection::Up,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.ry = -20000;
        let pressed_count = |e: &mut Engine, t: u64| {
            e.process(&s, t)
                .mouse_events
                .iter()
                .filter(|ev| ev.pressed)
                .count()
        };
        // Turbo 10 Гц: полупериод 50 мс — щелчок при входе, пауза, щелчок.
        assert_eq!(pressed_count(&mut e, 0), 1);
        assert_eq!(pressed_count(&mut e, 50), 0);
        assert_eq!(pressed_count(&mut e, 100), 1);
        assert_eq!(pressed_count(&mut e, 150), 0);
        assert_eq!(pressed_count(&mut e, 200), 1);
        // Выход из зоны сбрасывает Turbo: новый вход — снова сразу.
        let center = state(Buttons::empty());
        let _ = e.process(&center, 210);
        assert_eq!(pressed_count(&mut e, 220), 1);
    }

    #[test]
    fn trigger_zone_presses_button() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "full".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["button:B".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lt = 200;
        let out = e.process(&s, 0);
        assert!(out.pad.buttons.contains(Buttons::B));
        // Кнопка зоны должна держаться каждый кадр, пока триггер в зоне,
        // а не только в кадре входа (регрессия живого теста LT>90%).
        let out = e.process(&s, 16);
        assert!(out.pad.buttons.contains(Buttons::B));
        s.lt = 0;
        let out = e.process(&s, 32);
        assert!(!out.pad.buttons.contains(Buttons::B));
    }

    #[test]
    fn gyro_mouse_moves_only_with_activation_button() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro = crate::gyro::GyroSettings {
            enabled: true,
            smoothing: 0.0,
            deadzone_dps: 0.0,
            activation_button: Some("LT".into()),
            ..crate::gyro::GyroSettings::default()
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        assert_eq!(e.process(&s, 0).mouse_move, (0, 0));
        let mut s = state(Buttons::LT_DIGITAL);
        s.gyro = [0.0, 100.0, 0.0];
        // 100 °/с * 0.016 с * 2 counts/° = 3.2 -> 3 counts.
        assert_eq!(e.process(&s, 16).mouse_move, (3, 0));
    }

    #[test]
    fn gyro_stick_target_overrides_right_stick() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro = crate::gyro::GyroSettings {
            enabled: true,
            target: crate::gyro::GyroTarget::Stick,
            smoothing: 0.0,
            deadzone_dps: 0.0,
            stick_full_scale_dps: 600.0,
            ..crate::gyro::GyroSettings::default()
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 150.0, 0.0];
        let out = e.process(&s, 0);
        // 150/600 * sensitivity 2.0 = 0.5 -> половина отклонения.
        assert_eq!((out.pad.rx, out.pad.ry), (16384, 0));
    }

    #[test]
    fn virtual_gyro_written_to_pad_state() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro.virtual_gyro = crate::gyro::VirtualGyroSettings {
            enabled: true,
            scale_dps: 400.0,
            ..crate::gyro::VirtualGyroSettings::default()
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.rx = 32767;
        let out = e.process(&s, 0);
        assert!((out.pad.gyro[1] - 400.0).abs() < 1.0);
        assert_eq!(out.pad.gyro[0], 0.0);
    }

    #[test]
    fn gyro_invert_z_flips_roll_in_output() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro.invert_z = true;
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [10.0, 20.0, 30.0];
        assert_eq!(e.process(&s, 0).pad.gyro, [10.0, 20.0, -30.0]);
    }

    #[test]
    fn gyro_mapping_actions_toggle_master_switch() {
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::GyroToggle);
        map.insert("M2".into(), Action::GyroOff);
        map.insert("M3".into(), Action::GyroOn);
        let mut p = profile_with(map);
        // Gyro-aim в профиле выключен: без явного действия passthrough
        // в выходной пад сохраняется, мышь от gyro не двигается.
        p.gyro.smoothing = 0.0;
        p.gyro.deadzone_dps = 0.0;
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 0);
        assert_eq!(out.mouse_move, (0, 0));
        assert_eq!(out.pad.gyro, [0.0, 100.0, 0.0]);
        assert!(!out.gyro_on);
        // GyroToggle включает aim поверх gyro.enabled = false.
        let mut s = state(Buttons::M1);
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 16);
        assert_eq!(out.mouse_move, (3, 0));
        assert!(out.gyro_on);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        e.process(&s, 32);
        // Повторный GyroToggle выключает и aim, и выходной gyro.
        let mut s = state(Buttons::M1);
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 48);
        assert_eq!(out.mouse_move, (0, 0));
        assert_eq!(out.pad.gyro, [0.0; 3]);
        assert!(!out.gyro_on);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        e.process(&s, 64);
        // GyroOn / GyroOff идемпотентны и работают по фронту.
        let mut s = state(Buttons::M3);
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 80);
        assert_eq!(out.mouse_move, (3, 0));
        assert!(out.gyro_on);
        let mut s = state(Buttons::M2);
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 96);
        assert_eq!(out.mouse_move, (0, 0));
        assert_eq!(out.pad.gyro, [0.0; 3]);
        assert!(!out.gyro_on);
    }

    #[test]
    fn stick_to_mouse_moves_cursor() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.right_stick.deadzone = 0.0;
        p.stick_to_mouse = crate::stick_mouse::StickToMouseSettings {
            enabled: true,
            deadzone: 0.0,
            ..crate::stick_mouse::StickToMouseSettings::default()
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.rx = 32767;
        // Полное отклонение: 32767/32768 * 1000 counts/сек * 0.016 с = 15.999 -> 15.
        assert_eq!(e.process(&s, 0).mouse_move, (15, 0));
        assert_eq!(e.process(&s, 16).mouse_move, (16, 0));
        let s = state(Buttons::empty());
        assert_eq!(e.process(&s, 32).mouse_move, (0, 0));
    }

    #[test]
    fn mouse_to_stick_moves_target_stick_via_feed() {
        let mut p = profile_with(BTreeMap::new());
        p.mouse_to_stick = crate::stick_mouse::MouseToStickSettings {
            enabled: true,
            decay_ms: 0,
            ..crate::stick_mouse::MouseToStickSettings::default()
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        e.feed_mouse_delta(100, 0);
        e.feed_mouse_delta(0, -50);
        let out = e.process(&state(Buttons::empty()), 0);
        // 100 * 0.005 = 0.5 -> 16384; -50 * 0.005 = -0.25 -> -8192.
        assert_eq!((out.pad.rx, out.pad.ry), (16384, -8192));
        // Без новых дельт и с decay_ms=0 позиция сохраняется.
        let out = e.process(&state(Buttons::empty()), 16);
        assert_eq!((out.pad.rx, out.pad.ry), (16384, -8192));
    }

    #[test]
    fn analog_deadzone_in_engine() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.deadzone = 0.2;
        let mut e = Engine::new(p);
        let s = DeviceState {
            lx: 1000,
            ..DeviceState::default()
        };
        let out = e.process(&s, 0);
        assert_eq!(out.pad.lx, 0);
    }

    #[test]
    fn fractional_dt_scales_gyro_mouse() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro = crate::gyro::GyroSettings {
            enabled: true,
            smoothing: 0.0,
            deadzone_dps: 0.0,
            ..crate::gyro::GyroSettings::default()
        };
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        // 100 °/с * 0.0005 с * 2 = 0.1 counts — дробный dt не теряется.
        let out = e.process_with_dt(&s, 0, 0.5);
        assert_eq!(out.mouse_move, (0, 0));
        let mut total = 0;
        for k in 1..=10 {
            total += e.process_with_dt(&s, k, 0.5).mouse_move.0;
        }
        assert_eq!(total, 1);
    }

    #[test]
    fn validate_ok_and_bad() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        assert!(profile_with(map.clone()).validate().is_ok());
        map.insert(
            "NOPE".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        assert!(profile_with(map).validate().is_err());
    }

    fn radial_profile() -> Profile {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Radial {
                menu: "quick".into(),
            },
        );
        let mut p = profile_with(map);
        p.radial_menus = vec![crate::profile::RadialMenu {
            name: "quick".into(),
            sectors: vec![
                crate::profile::RadialSector {
                    label: "Вверх".into(),
                    target: "key:KEY_1".into(),
                },
                crate::profile::RadialSector {
                    label: "Вправо".into(),
                    target: "key:KEY_2".into(),
                },
                crate::profile::RadialSector {
                    label: "Вниз".into(),
                    target: "key:KEY_3".into(),
                },
                crate::profile::RadialSector {
                    label: "Влево".into(),
                    target: "key:KEY_4".into(),
                },
            ],
        }];
        assert!(p.validate().is_ok());
        p
    }

    #[test]
    fn radial_opens_while_source_held() {
        let mut e = Engine::new(radial_profile());
        let out = e.process(&state(Buttons::M1), 0);
        let menu = out.radial_menu.expect("меню должно открыться");
        assert_eq!(menu.name, "quick");
        assert_eq!(menu.labels.len(), 4);
        assert_eq!(menu.selected, None);
        assert!(out.key_events.is_empty());
    }

    #[test]
    fn radial_selects_sector_by_right_stick() {
        let mut e = Engine::new(radial_profile());
        let _ = e.process(&state(Buttons::M1), 0);
        let mut s = state(Buttons::M1);
        s.ry = -32767;
        let out = e.process(&s, 16);
        let menu = out.radial_menu.expect("меню должно быть открыто");
        assert_eq!(menu.selected, Some(0));
        let mut s = state(Buttons::M1);
        s.rx = 32767;
        let out = e.process(&s, 32);
        assert_eq!(out.radial_menu.as_ref().and_then(|m| m.selected), Some(1));
    }

    #[test]
    fn radial_fires_selected_sector_as_pulse_on_release() {
        let mut e = Engine::new(radial_profile());
        let _ = e.process(&state(Buttons::M1), 0);
        let mut s = state(Buttons::M1);
        s.ry = -32767;
        let _ = e.process(&s, 16);
        let out = e.process(&state(Buttons::empty()), 32);
        assert!(out.radial_menu.is_none());
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_1");
        assert!(out.key_events[0].pressed);
        let out = e.process(
            &state(Buttons::empty()),
            32 + crate::radial::RADIAL_PULSE_MS,
        );
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_1");
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn radial_release_without_selection_fires_nothing() {
        let mut e = Engine::new(radial_profile());
        let _ = e.process(&state(Buttons::M1), 0);
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.radial_menu.is_none());
        assert!(out.key_events.is_empty());
    }
}
