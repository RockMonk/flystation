//! Движок ремапа Фаза 3: кнопка->кнопка/клавиша/мышь, mute, swap, Turbo/Toggle.
//!
//! Чистая логика, без ОС и I/O. Время передаётся явно (now_ms) — тесты
//! детерминированы без VirtualClock. Аналог применяется из профиля.

use crate::activators::{Activator, ActivatorKind};
use crate::combos::{ComboEvent, ComboPlayer};
use crate::gyro::{virtual_gyro, GyroProcessor};
use crate::layers::{LayerStack, ShortcutDetector, SlotHotkeyDetector};
use crate::profile::{Action, Profile};
use crate::stick_mouse::{MouseToStickProcessor, StickSide, StickToMouseProcessor};
use flydigi_proto::{Buttons, DeviceState};
use std::collections::{HashMap, HashSet};

pub const ALL_BUTTONS: [(&str, Buttons); 19] = [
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
];

pub fn parse_button(name: &str) -> Option<Buttons> {
    match name {
        "A" | "BTN_SOUTH" => Some(Buttons::A),
        "B" | "BTN_EAST" => Some(Buttons::B),
        "X" | "BTN_WEST" => Some(Buttons::X),
        "Y" | "BTN_NORTH" => Some(Buttons::Y),
        "LB" | "BTN_TL" => Some(Buttons::LB),
        "RB" | "BTN_TR" => Some(Buttons::RB),
        "LS" | "BTN_THUMBL" => Some(Buttons::LS),
        "RS" | "BTN_THUMBR" => Some(Buttons::RS),
        "START" | "BTN_START" => Some(Buttons::START),
        "BACK" | "BTN_SELECT" => Some(Buttons::BACK),
        "GUIDE" | "BTN_MODE" => Some(Buttons::GUIDE),
        "M1" | "BTN_TRIGGER_HAPPY1" => Some(Buttons::M1),
        "M2" | "BTN_TRIGGER_HAPPY2" => Some(Buttons::M2),
        "M3" | "BTN_TRIGGER_HAPPY3" => Some(Buttons::M3),
        "M4" | "BTN_TRIGGER_HAPPY4" => Some(Buttons::M4),
        "C" | "BTN_TRIGGER_HAPPY5" => Some(Buttons::C),
        "Z" | "BTN_TRIGGER_HAPPY6" => Some(Buttons::Z),
        "LT" | "LT_DIGITAL" | "BTN_TL2" => Some(Buttons::LT_DIGITAL),
        "RT" | "RT_DIGITAL" | "BTN_TR2" => Some(Buttons::RT_DIGITAL),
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
}

#[derive(Debug)]
pub struct Engine {
    profile: Profile,
    prev_buttons: Buttons,
    toggle_latched: HashMap<String, bool>,
    turbo_on: HashMap<String, bool>,
    turbo_last_flip: HashMap<String, u64>,
    active_keys: HashSet<String>,
    active_mouse: HashSet<String>,
    activators: HashMap<String, Activator>,
    pulse_until: HashMap<String, u64>,
    prev_effective: HashMap<String, bool>,
    layer_stack: LayerStack,
    shortcut_detector: ShortcutDetector,
    slot_detector: SlotHotkeyDetector,
    combo_players: HashMap<String, ComboPlayer>,
    zone_active: std::collections::HashSet<String>,
    gyro_processor: GyroProcessor,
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
        Self {
            layer_stack: LayerStack::new(base),
            shortcut_detector,
            slot_detector,
            combo_players: HashMap::new(),
            zone_active: std::collections::HashSet::new(),
            gyro_processor: GyroProcessor::new(),
            prev_now_ms: None,
            stick_mouse_processor: StickToMouseProcessor::new(),
            mouse_stick_processor: MouseToStickProcessor::new(),
            pending_mouse_delta: (0, 0),
            profile,
            prev_buttons: Buttons::empty(),
            toggle_latched: HashMap::new(),
            turbo_on: HashMap::new(),
            turbo_last_flip: HashMap::new(),
            active_keys: HashSet::new(),
            active_mouse: HashSet::new(),
            activators: HashMap::new(),
            pulse_until: HashMap::new(),
            prev_effective: HashMap::new(),
        }
    }

    pub fn set_profile(&mut self, profile: Profile) {
        self.profile = profile;
        self.prev_buttons = Buttons::empty();
        self.toggle_latched.clear();
        self.turbo_on.clear();
        self.turbo_last_flip.clear();
        self.active_keys.clear();
        self.active_mouse.clear();
        self.activators.clear();
        self.pulse_until.clear();
        self.prev_effective.clear();
        self.combo_players.clear();
        self.zone_active.clear();
        self.gyro_processor.reset();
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
        self.layer_stack = LayerStack::new(base);
        self.shortcut_detector = ShortcutDetector::new(self.profile.shortcuts.clone())
            .unwrap_or_else(|_| ShortcutDetector::new(Vec::new()).unwrap());
        self.slot_detector = SlotHotkeyDetector::new(self.profile.slot_hotkeys.clone())
            .unwrap_or_else(|_| SlotHotkeyDetector::new(Vec::new()).unwrap());
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Дельты физической мыши для mouse→stick (p4-6): демон копит их
    /// между кадрами пада и передаёт сюда; process применяет сумму
    /// один раз и сбрасывает накопленное.
    pub fn feed_mouse_delta(&mut self, dx: i32, dy: i32) {
        self.pending_mouse_delta.0 = self.pending_mouse_delta.0.saturating_add(dx);
        self.pending_mouse_delta.1 = self.pending_mouse_delta.1.saturating_add(dy);
    }

    pub fn process(&mut self, input: &DeviceState, now_ms: u64) -> EngineOutput {
        let mut pad = *input;
        let (lx, ly) = self.profile.analog.left_stick.process(input.lx, input.ly);
        let (rx, ry) = self.profile.analog.right_stick.process(input.rx, input.ry);
        pad.lx = lx;
        pad.ly = ly;
        pad.rx = rx;
        pad.ry = ry;
        pad.lt = self.profile.analog.left_trigger.process(input.lt);
        pad.rt = self.profile.analog.right_trigger.process(input.rt);
        // Shift (p4-2): Shift-кнопки базового слоя удерживают целевой слой.
        if let Some(base) = self.profile.layers.first().cloned() {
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
        let active_layer_name = self.layer_stack.current().to_string();
        let layer_opt = self
            .profile
            .layers
            .iter()
            .find(|l| l.name == active_layer_name)
            .cloned()
            .or_else(|| self.profile.layers.first().cloned());
        let mut out_buttons = input.buttons;
        let mut key_events = Vec::new();
        let mut mouse_events = Vec::new();
        let mut rumble_events = Vec::new();
        if let Some(layer) = layer_opt.as_ref() {
            // Двухфазный ремап: сначала убираем все замапленные источники,
            // иначе swap A<->B сломается — цель первой записи будет удалена
            // при обработке второй (тест swap_a_b).
            for (name, flag) in ALL_BUTTONS {
                if layer.map.contains_key(name) {
                    out_buttons.remove(flag);
                }
            }
            for (name, flag) in ALL_BUTTONS {
                let pressed = input.buttons.contains(flag);
                let was_pressed = self.prev_buttons.contains(flag);
                let Some(action) = layer.map.get(name) else {
                    continue;
                };
                // Активатор (Фаза 4): не-Start активаторы дают импульс,
                // который превращается в виртуальное нажатие на 50 мс,
                // чтобы Button/Key/MouseButton успели сработать и отпуститься.
                let mut eff_pressed = pressed;
                let mut eff_was = was_pressed;
                if let Some(cfg) = layer.activators.get(name) {
                    if cfg.kind != ActivatorKind::Start {
                        let fired = self
                            .activators
                            .entry(name.to_string())
                            .or_insert_with(|| Activator::new(*cfg))
                            .update(pressed, now_ms);
                        if fired {
                            self.pulse_until.insert(name.to_string(), now_ms + 50);
                        }
                        eff_pressed = fired
                            || self
                                .pulse_until
                                .get(name)
                                .map(|&until| now_ms < until)
                                .unwrap_or(false);
                        eff_was = self
                            .prev_effective
                            .insert(name.to_string(), eff_pressed)
                            .unwrap_or(false);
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
                            key_events.push(KeyEvent {
                                code: code.clone(),
                                pressed: true,
                            });
                            self.active_keys.insert(code.clone());
                        } else if !eff_pressed && eff_was {
                            key_events.push(KeyEvent {
                                code: code.clone(),
                                pressed: false,
                            });
                            self.active_keys.remove(code);
                        }
                    }
                    Action::MouseButton { button } => {
                        if eff_pressed && !eff_was {
                            mouse_events.push(MouseEvent {
                                button: button.clone(),
                                pressed: true,
                            });
                            self.active_mouse.insert(button.clone());
                        } else if !eff_pressed && eff_was {
                            mouse_events.push(MouseEvent {
                                button: button.clone(),
                                pressed: false,
                            });
                            self.active_mouse.remove(button);
                        }
                    }
                    Action::Turbo { code, rate_hz } => {
                        let rate = (*rate_hz).clamp(1, 50) as u64;
                        let half = (1000 / rate / 2).max(1);
                        if pressed && !was_pressed {
                            self.turbo_on.insert(name.to_string(), true);
                            self.turbo_last_flip.insert(name.to_string(), now_ms);
                        }
                        if pressed {
                            let last = *self.turbo_last_flip.get(name).unwrap_or(&now_ms);
                            if now_ms.saturating_sub(last) >= half {
                                let on = !*self.turbo_on.get(name).unwrap_or(&true);
                                self.turbo_on.insert(name.to_string(), on);
                                self.turbo_last_flip.insert(name.to_string(), now_ms);
                            }
                            let on = *self.turbo_on.get(name).unwrap_or(&true);
                            if on {
                                if let Some(target) = parse_button(code) {
                                    out_buttons.insert(target);
                                } else if code.starts_with("KEY_")
                                    && !self.active_keys.contains(code)
                                {
                                    key_events.push(KeyEvent {
                                        code: code.clone(),
                                        pressed: true,
                                    });
                                    self.active_keys.insert(code.clone());
                                }
                            } else if code.starts_with("KEY_") && self.active_keys.contains(code) {
                                key_events.push(KeyEvent {
                                    code: code.clone(),
                                    pressed: false,
                                });
                                self.active_keys.remove(code);
                            }
                        } else {
                            if code.starts_with("KEY_") && self.active_keys.contains(code) {
                                key_events.push(KeyEvent {
                                    code: code.clone(),
                                    pressed: false,
                                });
                                self.active_keys.remove(code);
                            }
                            self.turbo_on.remove(name);
                            self.turbo_last_flip.remove(name);
                        }
                    }
                    Action::Toggle { code } => {
                        if pressed && !was_pressed {
                            let latched =
                                self.toggle_latched.entry(name.to_string()).or_insert(false);
                            *latched = !*latched;
                            if code.starts_with("KEY_") {
                                if *latched {
                                    key_events.push(KeyEvent {
                                        code: code.clone(),
                                        pressed: true,
                                    });
                                    self.active_keys.insert(code.clone());
                                } else {
                                    key_events.push(KeyEvent {
                                        code: code.clone(),
                                        pressed: false,
                                    });
                                    self.active_keys.remove(code);
                                }
                            }
                        }
                        let latched = *self.toggle_latched.get(name).unwrap_or(&false);
                        if latched {
                            if let Some(target) = parse_button(code) {
                                out_buttons.insert(target);
                            }
                        }
                    }
                    Action::Shift { .. } => {}
                    Action::Combo { name } => {
                        if eff_pressed && !eff_was {
                            if let Some(combo) = self
                                .profile
                                .combos
                                .iter()
                                .find(|c| &c.name == name)
                                .cloned()
                            {
                                let player = self
                                    .combo_players
                                    .entry(name.clone())
                                    .or_insert_with(|| ComboPlayer::new(combo));
                                if !player.is_running() {
                                    player.start(now_ms);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Комбо (p4-3): плееры обновляются каждый кадр, их события
        // применяются поверх обычного ремапа.
        let combo_names: Vec<String> = self.combo_players.keys().cloned().collect();
        let mut finished_combos = Vec::new();
        for cname in combo_names {
            let (events, running) = match self.combo_players.get_mut(&cname) {
                Some(player) => (player.update(now_ms), player.is_running()),
                None => continue,
            };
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
                        if self.active_keys.insert(code.clone()) {
                            key_events.push(KeyEvent {
                                code,
                                pressed: true,
                            });
                        }
                    }
                    ComboEvent::ReleaseKey { code } => {
                        if self.active_keys.remove(&code) {
                            key_events.push(KeyEvent {
                                code,
                                pressed: false,
                            });
                        }
                    }
                    ComboEvent::PressMouse { button } => {
                        if self.active_mouse.insert(button.clone()) {
                            mouse_events.push(MouseEvent {
                                button,
                                pressed: true,
                            });
                        }
                    }
                    ComboEvent::ReleaseMouse { button } => {
                        if self.active_mouse.remove(&button) {
                            mouse_events.push(MouseEvent {
                                button,
                                pressed: false,
                            });
                        }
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
                finished_combos.push(cname);
            }
        }
        for cname in finished_combos {
            self.combo_players.remove(&cname);
        }
        // Зоны стиков/триггеров (p4-4): величина считается по сырому
        // вводу, до deadzone и кривой. Вход в зону = нажатие маппингов,
        // выход = отпускание; до 3 маппингов на зону (analog.rs).
        let stick_mag = |x: i16, y: i16| -> f32 {
            ((x as f32 / 32768.0).powi(2) + (y as f32 / 32768.0).powi(2))
                .sqrt()
                .clamp(0.0, 1.0)
        };
        let zone_defs: Vec<(String, f32, Vec<crate::analog::AnalogZone>)> = vec![
            (
                "ls".into(),
                stick_mag(input.lx, input.ly),
                self.profile.analog.left_stick.zones.clone(),
            ),
            (
                "rs".into(),
                stick_mag(input.rx, input.ry),
                self.profile.analog.right_stick.zones.clone(),
            ),
            (
                "lt".into(),
                input.lt as f32 / 255.0,
                self.profile.analog.left_trigger.zones.clone(),
            ),
            (
                "rt".into(),
                input.rt as f32 / 255.0,
                self.profile.analog.right_trigger.zones.clone(),
            ),
        ];
        for (src, mag, zones) in &zone_defs {
            for zone in zones {
                let active = zone.contains(*mag);
                for mapping in &zone.mappings {
                    let id = format!("{src}:{}:{mapping}", zone.name);
                    if active {
                        // Кнопки пада живут в покадровом out_buttons и должны
                        // вставляться каждый кадр, пока зона активна; для
                        // клавиш/мыши повторное нажатие отсекают active_*.
                        self.zone_active.insert(id);
                        if let Some(code) = mapping.strip_prefix("key:") {
                            let code = code.to_string();
                            if self.active_keys.insert(code.clone()) {
                                key_events.push(KeyEvent {
                                    code,
                                    pressed: true,
                                });
                            }
                        } else if let Some(code) = mapping.strip_prefix("button:") {
                            if let Some(flag) = parse_button(code) {
                                out_buttons.insert(flag);
                            }
                        } else if let Some(btn) = mapping.strip_prefix("mouse:") {
                            let btn = btn.to_string();
                            if self.active_mouse.insert(btn.clone()) {
                                mouse_events.push(MouseEvent {
                                    button: btn,
                                    pressed: true,
                                });
                            }
                        }
                    } else if self.zone_active.remove(&id) {
                        if let Some(code) = mapping.strip_prefix("key:") {
                            if self.active_keys.remove(code) {
                                key_events.push(KeyEvent {
                                    code: code.to_string(),
                                    pressed: false,
                                });
                            }
                        } else if let Some(code) = mapping.strip_prefix("button:") {
                            if let Some(flag) = parse_button(code) {
                                out_buttons.remove(flag);
                            }
                        } else if let Some(btn) = mapping.strip_prefix("mouse:") {
                            if self.active_mouse.remove(btn) {
                                mouse_events.push(MouseEvent {
                                    button: btn.to_string(),
                                    pressed: false,
                                });
                            }
                        }
                    }
                }
            }
        }
        // Gyro (p4-5): dt — из явного времени кадра; активация — по
        // кнопке из настроек (или инвертированно), без кнопки — всегда.
        let dt_ms = self
            .prev_now_ms
            .map(|prev| now_ms.saturating_sub(prev))
            .unwrap_or(16);
        self.prev_now_ms = Some(now_ms);
        let gyro_settings = self.profile.gyro.clone();
        let gyro_active = match &gyro_settings.activation_button {
            None => true,
            Some(name) => {
                let held = parse_button(name)
                    .map(|flag| input.buttons.contains(flag))
                    .unwrap_or(false);
                held != gyro_settings.activation_invert
            }
        };
        let gyro_out =
            self.gyro_processor
                .process(&gyro_settings, input.gyro, dt_ms, now_ms, gyro_active);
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
        mouse_move.0 += sdx;
        mouse_move.1 += sdy;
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
        pad.buttons = out_buttons;
        self.prev_buttons = input.buttons;
        EngineOutput {
            pad,
            key_events,
            mouse_events,
            rumble_events,
            mouse_move,
            active_layer: self.layer_stack.current().to_string(),
            slot_request,
            shortcut_action,
        }
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "default".into(),
            device: "vader4pro".into(),
            layers: vec![crate::profile::Layer {
                name: "base".into(),
                map: Default::default(),
                activators: Default::default(),
            }],
            analog: Default::default(),
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            gyro: Default::default(),
            stick_to_mouse: Default::default(),
            mouse_to_stick: Default::default(),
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
            layers: vec![Layer {
                name: "base".into(),
                map,
                activators: Default::default(),
            }],
            analog: Default::default(),
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            gyro: Default::default(),
            stick_to_mouse: Default::default(),
            mouse_to_stick: Default::default(),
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

    #[test]
    fn shift_layer_activates_while_held() {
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
        let p = Profile {
            name: "test".into(),
            device: "vader4pro".into(),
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
            gyro: Default::default(),
            stick_to_mouse: Default::default(),
            mouse_to_stick: Default::default(),
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::M1 | Buttons::A), 0);
        assert_eq!(out.active_layer, "aim");
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        let out = e.process(&state(Buttons::A), 10);
        assert_eq!(out.active_layer, "base");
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
    fn trigger_zone_presses_button() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "full".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["button:B".into()],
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
}
