//! Движок ремапа: кнопка->кнопка/клавиша/мышь, mute, swap, Turbo/Toggle,
//! активаторы, Shift-слои, шорткаты, слоты, комбо, зоны, gyro, stick/mouse.
//!
//! Чистая логика, без ОС и I/O. Время передаётся явно (now_ms) — тесты
//! детерминированы без VirtualClock. Горячий путь (до 1000 Гц) не делает
//! аллокаций в установившемся режиме: слои и настройки берутся по ссылке,
//! состояние кнопок — массивы по индексу ALL_BUTTONS, строки создаются
//! только в моменты нажатий/отпусканий; имя слоя — Arc-клон, цепочка
//! Shift кэшируется по набору кнопок. Единственное исключение — снимок
//! открытого radial-меню (имя/подписи для оверлея).
//!
//! Нажатые клавиши/кнопки мыши хранятся с владельцами (слой, зона, комбо):
//! код отпускается, когда его отпустили ВСЕ владельцы. Смена слоя и смена
//! профиля обязательно досылают release — иначе клавиши залипали бы в
//! виртуальной клавиатуре (аудит 2026-12-04, P1).

use crate::activators::{Activator, ActivatorConfig, ActivatorKind};
use crate::analog::{parse_zone_action, parse_zone_target, ZoneAction};
use crate::combos::{ComboEvent, ComboPlayer};
use crate::gyro::{virtual_gyro, GyroActivationMode, GyroProcessor};
use crate::layers::{LayerStack, ShortcutDetector, SlotHotkeyDetector};
use crate::profile::{Action, Profile};
use crate::radial::{sector_from_stick, RadialSnapshot, RADIAL_PULSE_MS};
use crate::rumble::RumbleMode;
use crate::stick_mouse::{MouseToStickProcessor, StickSide, StickToMouseProcessor};
use flydigi_proto::{Buttons, DeviceState, Hat};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

// Канонический список кнопок и разбор имён живут в протокольном крейте:
// это часть нормализованного состояния устройства, а не логики маппинга.
// Реэкспорт сохраняет прежний путь `input_engine::engine::*`.
pub use flydigi_proto::state::{canonical_button_name, parse_button, ALL_BUTTONS};

const N: usize = ALL_BUTTONS.len();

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

impl RumbleEvent {
    /// Нулевой импульс: немедленно гасит combo-слот микшера (стоп
    /// привязки по отпусканию/toggle). Демон ставит until=now.
    pub const STOP: Self = Self {
        left: 0,
        right: 0,
        left_trigger: 0,
        right_trigger: 0,
        duration_ms: 0,
    };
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
    /// Имя активного слоя: Arc-клон без аллокации на кадр (аудит
    /// 2026-12-13, P2-2); обновляется только при смене слоя/профиля.
    pub active_layer: Arc<str>,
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
/// `Layer(idx)` — индекс источника в `ALL_BUTTONS`: два источника слоя
/// на один код (`M1->KEY_W`, `M2->KEY_W`) — разные владельцы, отпускание
/// одного не отпускает код, пока держит второй (аудит 2026-12-10, P1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Layer(usize),
    Zone(usize),
    Combo(usize),
    Radial,
    Binding(usize, usize),
}

type HeldMap = HashMap<String, Vec<Owner>>;

/// Приёмник упорядоченных событий кадра: владельцы пишут press/release
/// прямо в выходной список в момент генерации (аудит 2026-12-10, P1:
/// раздельные pressed/released списки теряли взаимный порядок —
/// `[press, release]` при живом владельце убивал код до повторного входа).
trait HeldEvent {
    fn push_press(&mut self, code: &str);
    fn push_release(&mut self, code: &str);
}

impl HeldEvent for Vec<KeyEvent> {
    fn push_press(&mut self, code: &str) {
        self.push(KeyEvent {
            code: code.to_string(),
            pressed: true,
        });
    }
    fn push_release(&mut self, code: &str) {
        self.push(KeyEvent {
            code: code.to_string(),
            pressed: false,
        });
    }
}

impl HeldEvent for Vec<MouseEvent> {
    fn push_press(&mut self, code: &str) {
        self.push(MouseEvent {
            button: code.to_string(),
            pressed: true,
        });
    }
    fn push_release(&mut self, code: &str) {
        self.push(MouseEvent {
            button: code.to_string(),
            pressed: false,
        });
    }
}

/// Нажать код от имени владельца; событие press — только если код
/// до этого никто не держал. Lookup без аллокаций в установившемся режиме.
fn press_held(owners: &mut HeldMap, code: &str, owner: Owner, events: &mut impl HeldEvent) {
    if let Some(set) = owners.get_mut(code) {
        if !set.contains(&owner) {
            set.push(owner);
            if set.len() == 1 {
                events.push_press(code);
            }
        }
    } else {
        owners.insert(code.to_string(), vec![owner]);
        events.push_press(code);
    }
}

/// Отпустить код от имени владельца; событие release — только когда
/// не осталось ни одного владельца.
fn release_held(owners: &mut HeldMap, code: &str, owner: Owner, events: &mut impl HeldEvent) {
    if let Some(set) = owners.get_mut(code) {
        if let Some(pos) = set.iter().position(|o| *o == owner) {
            set.swap_remove(pos);
            if set.is_empty() {
                owners.remove(code);
                events.push_release(code);
            }
        }
    }
}

/// Отпустить все коды конкретного владельца (конец комбо, импульс radial).
fn release_owner(owners: &mut HeldMap, owner: Owner, events: &mut impl HeldEvent) {
    owners.retain(|code, set| {
        if let Some(pos) = set.iter().position(|o| *o == owner) {
            set.swap_remove(pos);
            if set.is_empty() {
                events.push_release(code);
                return false;
            }
        }
        true
    });
}

/// Отпустить все коды слоя любого источника (смена слоя).
fn release_layer_owners(owners: &mut HeldMap, events: &mut impl HeldEvent) {
    owners.retain(|code, set| {
        set.retain(|o| !matches!(o, Owner::Layer(_)));
        if set.is_empty() {
            events.push_release(code);
            return false;
        }
        true
    });
}

/// Отпустить всё (смена профиля): вызывающий досылает эти release в PAL.
fn drain_held(owners: &mut HeldMap, events: &mut impl HeldEvent) {
    for (code, set) in owners.drain() {
        if !set.is_empty() {
            events.push_release(&code);
        }
    }
}

/// Применить цель удержания зоны (Hold или одну цель Chord): клавиши и
/// мышь — по фронту зоны, кнопки пада — покадрово в out_buttons, пока
/// зона активна.
#[allow(clippy::too_many_arguments)] // все параметры кадра зоны одним хелпером
fn apply_zone_hold_target(
    kind: &str,
    code: &str,
    active: bool,
    entered: bool,
    exited: bool,
    owner: Owner,
    out_buttons: &mut Buttons,
    key_owners: &mut HeldMap,
    mouse_owners: &mut HeldMap,
    key_events: &mut Vec<KeyEvent>,
    mouse_events: &mut Vec<MouseEvent>,
) {
    match kind {
        "key" => {
            if entered {
                press_held(key_owners, code, owner, key_events);
            } else if exited {
                release_held(key_owners, code, owner, key_events);
            }
        }
        "button" => {
            if active {
                if let Some(flag) = parse_button(code) {
                    out_buttons.insert(flag);
                }
            }
        }
        "mouse" => {
            if entered {
                press_held(mouse_owners, code, owner, mouse_events);
            } else if exited {
                release_held(mouse_owners, code, owner, mouse_events);
            }
        }
        _ => {}
    }
}

/// Открытое radial-меню: имя, индекс кнопки-источника в ALL_BUTTONS,
/// выбранный сектор (None — стик в мёртвой зоне).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RadialSource {
    Button(usize),
    Zone(usize, usize),
    Binding(usize, usize),
}

#[derive(Debug, Clone)]
struct RadialOpen {
    menu: String,
    source: RadialSource,
    selected: Option<usize>,
}

/// Импульс действия выбранного сектора: цель (`key:`/`button:`/`mouse:`)
/// удерживается до `until`, затем отпускается.
#[derive(Debug, Clone)]
struct RadialPulse {
    target: String,
    until: u64,
}

/// Исполнительное состояние одного источника действия (основного
/// действия кнопки или привязки активатора): Turbo/Toggle у каждого
/// источника своё, чтобы несколько действий одной кнопки не делили защёлки.
#[derive(Debug, Clone, Copy, Default)]
struct ActionExecState {
    toggle_latched: bool,
    turbo_on: bool,
    turbo_last_flip: u64,
    turbo_blocked: bool,
}

/// Состояние одной дополнительной привязки активатора.
#[derive(Debug, Default)]
struct BindingState {
    detector: Option<Activator>,
    pulse_until: u64,
    prev_effective: bool,
    exec: ActionExecState,
}

/// Контекст исполнения действия: все изменяемые поля движка пучком,
/// чтобы исполнитель был свободной функцией (цикл кнопок держит
/// заимствование слоя из профиля).
struct ActionExecCtx<'a> {
    profile: &'a Profile,
    out_buttons: &'a mut Buttons,
    key_owners: &'a mut HeldMap,
    mouse_owners: &'a mut HeldMap,
    key_events: &'a mut Vec<KeyEvent>,
    mouse_events: &'a mut Vec<MouseEvent>,
    combo_players: &'a mut Vec<Option<ComboPlayer>>,
    radial: &'a mut Option<RadialOpen>,
    gyro_master_on: &'a mut Option<bool>,
    radial_fire: &'a mut bool,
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
    /// Состояние дополнительных привязок активаторов:
    /// (индекс слоя, индекс привязки в слое) -> детектор/импульс/исполнение.
    binding_states: HashMap<(usize, usize), BindingState>,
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
    /// Защёлки Toggle-маппингов зон: (zone_idx, map_idx) -> включено.
    /// Живут между выходами из зоны; release_held/set_profile сбрасывают.
    zone_toggle: HashMap<(usize, usize), bool>,
    /// Кнопки пада, удержанные шагами комбо (`PressButton` без парного
    /// `ReleaseButton`): (комбо, флаг). Применяются каждый кадр, пока
    /// комбо не отпустит кнопку или не завершится (аудит 2026-12-10:
    /// раньше кнопка жила один кадр события и пропадала на Pause).
    combo_held_buttons: Vec<(usize, Buttons)>,
    /// Привязки вибрации поверх маппингов: плееры паттернов по каноническому
    /// имени кнопки-источника (изолированы от Action::Combo).
    rumble_players: BTreeMap<String, ComboPlayer>,
    /// Предрасчёт: есть ли в профиле привязки вибрации — горячий путь
    /// пропускает обработку без аллокаций (как has_button_shift, P2-2).
    has_rumble_bindings: bool,
    /// Предыдущая активность маппингов зон: (zone_idx, map_idx) -> активна.
    /// Зоны клавиш/мыши работают по фронту входа/выхода, а не по уровню:
    /// после `release_held` активная зона не пережмёт код сама.
    zone_prev_active: HashMap<(usize, usize), bool>,
    /// Turbo-маппинги зон, подавленные `release_held` до выхода из зоны.
    zone_suppressed: std::collections::HashSet<(usize, usize)>,
    /// Источники Turbo, подавленные `release_held` до физического отпускания.
    turbo_blocked: [bool; N],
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
    /// Кэш цепочки Shift (аудит 2026-12-13, P2-2): профили без Shift
    /// цепочку не строят вовсе; с кнопочным Shift пересчёт только при
    /// изменении набора кнопок; зонный Shift зависит от аналога и
    /// пересчитывается каждый кадр (такие профили редки).
    has_button_shift: bool,
    has_zone_shift: bool,
    shift_cache_key: Buttons,
    shift_cache_valid: bool,
    shift_cache_path: Vec<String>,
    shift_cache_current: usize,
    /// Гистерезис зон (P2-1): активность зоны прошлого кадра по
    /// глобальному индексу зоны (порядок LS/RS/LT/RT).
    zone_hyst: Vec<bool>,
    /// Имя активного слоя для EngineOutput: клон Arc — без аллокации.
    active_layer_name: Arc<str>,
}

/// Признаки профиля для горячего пути: есть ли Shift среди действий
/// кнопок и среди маппингов зон. Пересчёт только при смене профиля.
fn profile_shift_flags(profile: &Profile) -> (bool, bool) {
    let button = profile
        .layers
        .iter()
        .any(|l| l.map.values().any(|a| matches!(a, Action::Shift { .. })));
    let zone = [
        &profile.analog.left_stick.zones,
        &profile.analog.right_stick.zones,
        &profile.analog.left_trigger.zones,
        &profile.analog.right_trigger.zones,
    ]
    .iter()
    .any(|zones| {
        zones.iter().any(|z| {
            z.mappings
                .iter()
                .any(|m| matches!(parse_zone_action(m), Some(ZoneAction::Shift(_))))
        })
    });
    (button, zone)
}

/// Сколько всего зон в профиле (размер массива гистерезиса).
fn profile_zone_count(profile: &Profile) -> usize {
    profile.analog.left_stick.zones.len()
        + profile.analog.right_stick.zones.len()
        + profile.analog.left_trigger.zones.len()
        + profile.analog.right_trigger.zones.len()
}

/// Исполнить одно действие источника (основной кнопки или привязки
/// активатора) при эффективном нажатии eff_pressed (с учётом импульса
/// активатора у вызывающего). `owner`/`radial_source` различают
/// источники одних кодов и radial-меню разных источников.
#[allow(clippy::too_many_arguments)]
fn execute_action(
    ctx: &mut ActionExecCtx,
    action: &Action,
    state: &mut ActionExecState,
    owner: Owner,
    radial_source: RadialSource,
    eff_pressed: bool,
    eff_was: bool,
    now_ms: u64,
    stick_rx: i16,
    stick_ry: i16,
) {
    match action {
        Action::Button { code } => {
            if code.eq_ignore_ascii_case("none")
                || code.eq_ignore_ascii_case("mute")
                || code.is_empty()
            {
            } else if let Some(target) = parse_button(code) {
                if eff_pressed {
                    ctx.out_buttons.insert(target);
                }
            }
        }
        Action::Key { code } => {
            if eff_pressed && !eff_was {
                press_held(ctx.key_owners, code, owner, ctx.key_events);
            } else if !eff_pressed && eff_was {
                release_held(ctx.key_owners, code, owner, ctx.key_events);
            }
        }
        Action::MouseButton { button } => {
            if eff_pressed && !eff_was {
                press_held(ctx.mouse_owners, button, owner, ctx.mouse_events);
            } else if !eff_pressed && eff_was {
                release_held(ctx.mouse_owners, button, owner, ctx.mouse_events);
            }
        }
        Action::Turbo { code, rate_hz } => {
            let rate = (*rate_hz).clamp(1, 50) as u64;
            let half = (1000 / rate / 2).max(1);
            // Аудит 2026-12-10: турбо работает от ЭФФЕКТИВНОГО
            // нажатия (с учётом активатора), а не сырого —
            // раньше Double+Turbo стартовал с первого клика.
            // Блокировка после release_held — до отпускания.
            if state.turbo_blocked {
                if !eff_pressed {
                    state.turbo_blocked = false;
                    state.turbo_on = false;
                    state.turbo_last_flip = 0;
                    if code.starts_with("KEY_") {
                        release_held(ctx.key_owners, code, owner, ctx.key_events);
                    }
                }
            } else if eff_pressed && !eff_was {
                state.turbo_on = true;
                state.turbo_last_flip = now_ms;
            }
            if !state.turbo_blocked && eff_pressed {
                if now_ms.saturating_sub(state.turbo_last_flip) >= half {
                    state.turbo_on = !state.turbo_on;
                    state.turbo_last_flip = now_ms;
                }
                if state.turbo_on {
                    if let Some(target) = parse_button(code) {
                        ctx.out_buttons.insert(target);
                    } else if code.starts_with("KEY_") {
                        press_held(ctx.key_owners, code, owner, ctx.key_events);
                    }
                } else if code.starts_with("KEY_") {
                    release_held(ctx.key_owners, code, owner, ctx.key_events);
                }
            } else if !state.turbo_blocked {
                if code.starts_with("KEY_") {
                    release_held(ctx.key_owners, code, owner, ctx.key_events);
                }
                state.turbo_on = false;
                state.turbo_last_flip = 0;
            }
        }
        Action::Toggle { code } => {
            // Как и Turbo, Toggle — от эффективного нажатия:
            // Double+Toggle не переключается с первого клика.
            if eff_pressed && !eff_was {
                state.toggle_latched = !state.toggle_latched;
                if code.starts_with("KEY_") {
                    if state.toggle_latched {
                        press_held(ctx.key_owners, code, owner, ctx.key_events);
                    } else {
                        release_held(ctx.key_owners, code, owner, ctx.key_events);
                    }
                }
            }
            if state.toggle_latched {
                if let Some(target) = parse_button(code) {
                    ctx.out_buttons.insert(target);
                }
            }
        }
        Action::Shift { .. } => {}
        Action::GyroToggle => {
            if eff_pressed && !eff_was {
                *ctx.gyro_master_on =
                    Some(!(*ctx.gyro_master_on).unwrap_or(ctx.profile.gyro.enabled));
            }
        }
        Action::GyroOn => {
            if eff_pressed && !eff_was {
                *ctx.gyro_master_on = Some(true);
            }
        }
        Action::GyroOff => {
            if eff_pressed && !eff_was {
                *ctx.gyro_master_on = Some(false);
            }
        }
        Action::Chord { targets } => {
            // Комбо: одновременное нажатие всех целей, пока
            // источник зажат. Клавиши/мышь — по краям через
            // владельцев, кнопки пада — покадрово в out_buttons.
            for t in targets {
                if let Some(code) = t.strip_prefix("key:") {
                    if eff_pressed && !eff_was {
                        press_held(ctx.key_owners, code, owner, ctx.key_events);
                    } else if !eff_pressed && eff_was {
                        release_held(ctx.key_owners, code, owner, ctx.key_events);
                    }
                } else if let Some(code) = t.strip_prefix("button:") {
                    if eff_pressed {
                        if let Some(flag) = parse_button(code) {
                            ctx.out_buttons.insert(flag);
                        }
                    }
                } else if let Some(btn) = t.strip_prefix("mouse:") {
                    if eff_pressed && !eff_was {
                        press_held(ctx.mouse_owners, btn, owner, ctx.mouse_events);
                    } else if !eff_pressed && eff_was {
                        release_held(ctx.mouse_owners, btn, owner, ctx.mouse_events);
                    }
                }
            }
        }
        Action::Radial { menu } => {
            // Radial-меню (4b): открыто, пока зажата кнопка-
            // источник; сектор — отклонение правого стика;
            // при отпускании действие сектора — импульс.
            if eff_pressed && !eff_was && ctx.profile.radial_menus.iter().any(|m| &m.name == menu) {
                *ctx.radial = Some(RadialOpen {
                    menu: menu.clone(),
                    source: radial_source,
                    selected: None,
                });
            }
            if eff_pressed {
                if let Some(open) = (*ctx.radial).as_mut() {
                    let count = ctx
                        .profile
                        .radial_menus
                        .iter()
                        .find(|m| m.name == *menu)
                        .map(|m| m.sectors.len())
                        .unwrap_or(0);
                    open.selected = sector_from_stick(
                        stick_rx as f32 / 32768.0,
                        stick_ry as f32 / 32768.0,
                        count,
                    );
                }
            } else if eff_was
                && (*ctx.radial).as_ref().map(|open| open.source) == Some(radial_source)
            {
                *ctx.radial_fire = true;
            }
        }
        Action::Combo { name } => {
            if eff_pressed && !eff_was {
                if let Some(idx) = ctx.profile.combos.iter().position(|c| &c.name == name) {
                    let slot = &mut ctx.combo_players[idx];
                    if slot.is_none() {
                        *slot = Some(ComboPlayer::new(ctx.profile.combos[idx].clone()));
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

impl Engine {
    pub fn new(profile: Profile) -> Self {
        // Best-effort нормализация алиасов источников: профиль, собранный
        // не через from_toml (UI черновик, тесты), тоже должен работать.
        // Конфликт алиасов при этом игнорируется — полную валидацию на
        // границе делают IPC/CLI через Profile::validate.
        let mut profile = profile;
        let _ = profile.canonicalize_button_names();
        profile.stick_to_mouse.migrate_legacy();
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
        let (has_button_shift, has_zone_shift) = profile_shift_flags(&profile);
        let zone_hyst = vec![false; profile_zone_count(&profile)];
        let active_layer_name: Arc<str> = Arc::from(base.as_str());
        Self {
            layer_stack: LayerStack::new(base.clone()),
            prev_layer: base,
            has_button_shift,
            has_zone_shift,
            shift_cache_key: Buttons::empty(),
            shift_cache_valid: false,
            shift_cache_path: Vec::new(),
            shift_cache_current: 0,
            zone_hyst,
            active_layer_name,
            shortcut_detector,
            slot_detector,
            combo_players,
            combo_stick: [None; 2],
            combo_trigger: [None; 2],
            zone_turbo: HashMap::new(),
            zone_toggle: HashMap::new(),
            combo_held_buttons: Vec::new(),
            rumble_players: BTreeMap::new(),
            has_rumble_bindings: profile.layers.iter().any(|l| !l.rumble.is_empty()),
            zone_prev_active: HashMap::new(),
            zone_suppressed: std::collections::HashSet::new(),
            turbo_blocked: [false; N],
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
            binding_states: HashMap::new(),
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
        // Полный стоп (аудит 2026-12-10, P1): раньше отпускались только
        // владельцы кодов, а зоны/турбо/комбо следующим же кадром жали
        // свои коды снова — mute на время записи макроса не работал.
        // Комбо останавливаем, их аналоговые переопределения и удержанные
        // кнопки пада сбрасываем, импульсы активаторов гасим.
        for slot in &mut self.combo_players {
            if let Some(player) = slot.as_mut() {
                player.stop();
            }
        }
        self.combo_held_buttons.clear();
        self.rumble_players.clear();
        self.combo_stick = [None; 2];
        self.combo_trigger = [None; 2];
        self.pulse_until = [0; N];
        // Зажатые сейчас источники турбо блокируем до физического
        // отпускания: иначе турбо пережмёт цель в следующем кадре.
        for (i, (_, flag)) in ALL_BUTTONS.iter().enumerate() {
            if self.prev_buttons.contains(*flag) {
                self.turbo_blocked[i] = true;
            }
            self.turbo_on[i] = false;
            self.turbo_last_flip[i] = 0;
        }
        // Активные сейчас зоны: обычные не пережмут (состояние фронта —
        // в zone_prev_active), turbo-маппинги подавляем до выхода из зоны.
        self.zone_suppressed = self
            .zone_prev_active
            .iter()
            .filter(|(_, active)| **active)
            .map(|(key, _)| *key)
            .collect();
        // Toggle-цели зон отпущены drain_held ниже — защёлки забываем,
        // иначе включённая клавиша/кнопка мыши потеряла бы владельца.
        self.zone_toggle.clear();
        // Главные Toggle-защёлки кнопок — тоже (аудит 2026-12-13, P3-1):
        // иначе после unmute защёлка «вкл», а код отпущен, и следующее
        // нажатие гасит несуществующее удержание.
        self.toggle_latched = [false; N];
        // Привязки активаторов: импульсы гасим, турбо блокируем до
        // отпускания (как источники кнопок выше); детекторы не сбрасываем.
        for ((layer_idx, bi), st) in &mut self.binding_states {
            st.pulse_until = 0;
            st.exec.turbo_on = false;
            st.exec.turbo_last_flip = 0;
            st.exec.toggle_latched = false;
            let held = self
                .profile
                .layers
                .get(*layer_idx)
                .and_then(|l| l.activator_bindings.get(*bi))
                .and_then(|b| parse_button(&b.button))
                .map(|flag| self.prev_buttons.contains(flag))
                .unwrap_or(false);
            if held {
                st.exec.turbo_blocked = true;
            }
        }
        let mut key_events = Vec::new();
        let mut mouse_events = Vec::new();
        drain_held(&mut self.key_owners, &mut key_events);
        drain_held(&mut self.mouse_owners, &mut mouse_events);
        ReleaseBatch {
            key_events,
            mouse_events,
        }
    }

    /// Горячая замена профиля. Возвращает release-события для всего, что
    /// было зажато старым профилем — вызывающий ОБЯЗАН дослать их в
    /// виртуальные клавиатуру/мышь, иначе коды залипнут.
    pub fn set_profile(&mut self, profile: Profile) -> ReleaseBatch {
        let batch = self.release_held();
        let mut profile = profile;
        let _ = profile.canonicalize_button_names();
        profile.stick_to_mouse.migrate_legacy();
        self.profile = profile;
        // prev_buttons НЕ сбрасываем: это последнее физическое состояние.
        // Сброс в empty заставлял детекторы шорткатов/слотов и краевую
        // логику видеть удержанную хорду как новое нажатие (аудит 2026-12-10).
        // Детекторы ниже сеются этим состоянием.
        self.toggle_latched = [false; N];
        self.turbo_on = [false; N];
        self.turbo_last_flip = [0; N];
        self.activators = std::array::from_fn(|_| None);
        self.pulse_until = [0; N];
        self.prev_effective = [false; N];
        self.combo_players = vec![None; self.profile.combos.len()];
        self.combo_stick = [None; 2];
        self.combo_trigger = [None; 2];
        self.combo_held_buttons.clear();
        self.rumble_players.clear();
        self.has_rumble_bindings = self.profile.layers.iter().any(|l| !l.rumble.is_empty());
        self.zone_turbo.clear();
        self.zone_prev_active.clear();
        self.zone_suppressed.clear();
        self.zone_toggle.clear();
        self.binding_states.clear();
        self.turbo_blocked = [false; N];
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
        let (has_button_shift, has_zone_shift) = profile_shift_flags(&self.profile);
        self.has_button_shift = has_button_shift;
        self.has_zone_shift = has_zone_shift;
        self.shift_cache_valid = false;
        self.shift_cache_path.clear();
        self.shift_cache_current = 0;
        self.zone_hyst = vec![false; profile_zone_count(&self.profile)];
        self.active_layer_name = Arc::from(self.layer_stack.base());
        self.shortcut_detector = ShortcutDetector::new(self.profile.shortcuts.clone())
            .unwrap_or_else(|_| ShortcutDetector::new(Vec::new()).unwrap());
        self.slot_detector = SlotHotkeyDetector::new(self.profile.slot_hotkeys.clone())
            .unwrap_or_else(|_| SlotHotkeyDetector::new(Vec::new()).unwrap());
        self.shortcut_detector.seed(self.prev_buttons);
        self.slot_detector.seed(self.prev_buttons);
        batch
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Активность зоны с гистерезисом (аудит 2026-12-13, P2-1): вход —
    /// по обычным границам, удержание активной — по расширенным на
    /// ZONE_HYSTERESIS. Читает состояние прошлого кадра; записывает его
    /// только основной цикл зон (Shift-расчёт в начале кадра — нет).
    fn zone_active_now(
        &self,
        zone_idx: usize,
        src: usize,
        zone: &crate::analog::AnalogZone,
        mags: &[f32; 4],
        stick_xy: &[(f32, f32); 4],
    ) -> bool {
        let was = self.zone_hyst.get(zone_idx).copied().unwrap_or(false);
        if src < 2 {
            if was {
                zone.contains_directional_hyst(
                    mags[src],
                    stick_xy[src].0,
                    stick_xy[src].1,
                    crate::analog::ZONE_HYSTERESIS,
                )
            } else {
                zone.contains_directional(mags[src], stick_xy[src].0, stick_xy[src].1)
            }
        } else if was {
            zone.contains_hyst(mags[src], crate::analog::ZONE_HYSTERESIS)
        } else {
            zone.contains(mags[src])
        }
    }

    /// Применить импульс radial-сектора кадра: цель удерживается до
    /// дедлайна, затем отпускается владельцем Radial.
    fn apply_radial_pulse(
        &mut self,
        now_ms: u64,
        out_buttons: &mut Buttons,
        key_events: &mut Vec<KeyEvent>,
        mouse_events: &mut Vec<MouseEvent>,
    ) {
        if let Some(pulse) = self.radial_pulse.take() {
            if now_ms < pulse.until {
                match crate::profile::parse_target(&pulse.target) {
                    Some(("key", code)) => {
                        press_held(&mut self.key_owners, code, Owner::Radial, key_events)
                    }
                    Some(("mouse", button)) => {
                        press_held(&mut self.mouse_owners, button, Owner::Radial, mouse_events)
                    }
                    Some(("button", name)) => {
                        if let Some(flag) = parse_button(name) {
                            out_buttons.insert(flag);
                        }
                    }
                    _ => {}
                }
                self.radial_pulse = Some(pulse);
            } else {
                release_owner(&mut self.key_owners, Owner::Radial, key_events);
                release_owner(&mut self.mouse_owners, Owner::Radial, mouse_events);
            }
        }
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
            until: now_ms.saturating_add(RADIAL_PULSE_MS),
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
        // Аудит 2026-12-10: время в движке монотонно. Скачок wall clock
        // назад (или ручной now_ms меньше прошлого) клампится к последнему
        // кадру — дедлайны не замораживаются и не «вспоминают» окно Double.
        let now_ms = match self.prev_now_ms {
            Some(prev) => now_ms.max(prev),
            None => now_ms,
        };
        let dt_ms = if dt_ms.is_finite() {
            dt_ms.clamp(0.0, 100.0)
        } else {
            0.0
        };
        let mut pad = *input;
        // Санитайз float-входа на границе движка (страховочный слой поверх
        // санитайза в парсерах): NaN/Inf gyro/accel не доходят до
        // процессоров и выходного пада.
        for v in &mut pad.gyro {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        for v in &mut pad.accel {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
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
        // События клавиш/мыши владельцы пишут прямо в key_events/mouse_events
        // в момент генерации — порядок press/release внутри кадра сохраняется.

        // Shift (p4-2): Shift-кнопки базового слоя и уже активного
        // (сдвинутого) слоя удерживают целевой слой. Аудит 2026-12-10:
        // раньше смотрелся только базовый слой — вложенный Shift из
        // сдвинутого слоя был мёртв при валидном профиле.
        // Величины зон и списки зон нужны рано: Shift-маппинг зоны
        // влияет на активный слой уже этого кадра (как Shift-кнопка).
        // Величина — по сырому вводу, до deadzone и кривой.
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
        // Активный Shift зоны: последний совпавший в порядке
        // LS -> RS -> LT -> RT побеждает (зоны глобальны, не по слоям).
        // Активность — с гистерезисом прошлого кадра (как в основном
        // цикле зон ниже), иначе Shift-зона дрожала бы на границе.
        let mut zone_shift_target: Option<&str> = None;
        {
            let mut zi = 0usize;
            for (src, zones) in zone_lists.iter().enumerate() {
                for zone in zones.iter() {
                    let active = self.zone_active_now(zi, src, zone, &mags, &stick_xy);
                    zi += 1;
                    if !active {
                        continue;
                    }
                    for mapping in &zone.mappings {
                        if let Some(ZoneAction::Shift(layer)) = parse_zone_action(mapping) {
                            if self.profile.layers.iter().any(|l| l.name == layer) {
                                zone_shift_target = Some(layer);
                            }
                        }
                    }
                }
            }
        }
        // Индекс (не имя) сдвинутого слоя на старте кадра: Copy, не держит
        // заимствование layer_stack через активацию ниже.
        let shifted_at_start_idx: Option<usize> = self
            .layer_stack
            .shifted()
            .and_then(|s| self.profile.layers.iter().position(|l| l.name == s));
        // Активный слой вычисляется проходом цепочки от базового слоя:
        // удерживаемый Shift в текущем слое ведёт в целевой, оттуда —
        // дальше (вложенные слои). Отпускание источника обрывает цепочку
        // на предыдущем слое без мерцания; отпускание всех — возврат в
        // базовый. Аудит 2026-12-13 (P2-2): профили без Shift цепочку не
        // строят вовсе; кнопочный Shift кэшируется по набору кнопок
        // (пересчёт только при изменении); зонный Shift зависит от
        // аналога — пересчёт каждый кадр. `shift_cache_path` — слои
        // цепочки для подавления Shift-источников в паде ниже.
        let need_walk = self.has_button_shift || zone_shift_target.is_some();
        if need_walk {
            let cache_hit = self.has_button_shift
                && !self.has_zone_shift
                && self.shift_cache_valid
                && self.shift_cache_key == input.buttons;
            if !cache_hit {
                self.shift_cache_path.clear();
                self.shift_cache_current = 0;
                if !self.profile.layers.is_empty() {
                    self.shift_cache_path
                        .push(self.profile.layers[0].name.clone());
                    loop {
                        let next: Option<&str> = {
                            let current = &self.shift_cache_path[self.shift_cache_current];
                            self.profile
                                .layers
                                .iter()
                                .find(|l| l.name == *current)
                                .and_then(|layer| {
                                    layer.map.iter().find_map(|(name, action)| {
                                        if let Action::Shift { layer: target } = action {
                                            let flag = parse_button(name)?;
                                            if input.buttons.contains(flag) {
                                                return Some(target.as_str());
                                            }
                                        }
                                        None
                                    })
                                })
                        };
                        match next {
                            Some(target) if !self.shift_cache_path.iter().any(|s| s == target) => {
                                self.shift_cache_path.push(target.to_string());
                                self.shift_cache_current = self.shift_cache_path.len() - 1;
                            }
                            _ => break,
                        }
                    }
                }
                // Shift зоны поверх цепочки кнопок: целевой слой активен,
                // пока вход в зоне (цель — база = возврат в базу).
                if let Some(target) = zone_shift_target {
                    if let Some(pos) = self.shift_cache_path.iter().position(|s| s == target) {
                        self.shift_cache_current = pos;
                    } else if !self.shift_cache_path.is_empty() {
                        self.shift_cache_path.push(target.to_string());
                        self.shift_cache_current = self.shift_cache_path.len() - 1;
                    }
                }
                self.shift_cache_key = input.buttons;
                self.shift_cache_valid = true;
            }
            // Активация из кэша: allocate только при реальной смене слоя.
            if let Some(current) = self.shift_cache_path.get(self.shift_cache_current) {
                if current != &self.shift_cache_path[0] {
                    if self.layer_stack.shifted() != Some(current.as_str()) {
                        self.layer_stack.activate_shift(current);
                    }
                } else {
                    self.layer_stack.clear();
                }
            }
        } else if self.layer_stack.shifted().is_some() {
            self.layer_stack.clear();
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
        let layer_changed = active_name != self.prev_layer;
        if layer_changed {
            release_layer_owners(&mut self.key_owners, &mut key_events);
            release_layer_owners(&mut self.mouse_owners, &mut mouse_events);
            release_owner(&mut self.key_owners, Owner::Radial, &mut key_events);
            release_owner(&mut self.mouse_owners, Owner::Radial, &mut mouse_events);
            self.radial = None;
            self.radial_pulse = None;
            self.toggle_latched = [false; N];
            self.turbo_on = [false; N];
            self.turbo_last_flip = [0; N];
            self.pulse_until = [0; N];
            self.prev_effective = [false; N];
            self.binding_states.clear();
            self.prev_layer = active_name.to_string();
            self.active_layer_name = Arc::from(active_name);
        }
        let layer_opt = self
            .profile
            .layers
            .iter()
            .find(|l| l.name == active_name)
            .or_else(|| self.profile.layers.first());
        let active_layer_idx = self
            .profile
            .layers
            .iter()
            .position(|l| l.name == active_name)
            .unwrap_or(0);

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
            // Аудит 2026-12-10: Shift-кнопки слоёв-кандидатов (базовый,
            // сдвинутый на старте кадра, активный после Shift-обработки,
            // цепочка Shift этого кадра) не должны протекать в виртуальный
            // пад, находясь в сдвинутом слое, где они не замаплены
            // (раньше оставались в out_buttons). Без Shift в профиле
            // подавлять нечего — блок пропускается (P2-2, без аллокаций).
            if self.has_button_shift || self.has_zone_shift {
                for (li, l) in self.profile.layers.iter().enumerate() {
                    let is_candidate = li == 0
                        || Some(li) == shifted_at_start_idx
                        || l.name == active_name
                        || self.shift_cache_path.iter().any(|s| s == &l.name);
                    if !is_candidate {
                        continue;
                    }
                    for (name, action) in &l.map {
                        if matches!(action, Action::Shift { .. }) {
                            if let Some(flag) = parse_button(name) {
                                out_buttons.remove(flag);
                            }
                        }
                    }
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
                // Аудит 2026-12-10: при смене слоя в этом кадре удержанная
                // кнопка переприменяется в новом слое (eff_was=false):
                // владельцы прежнего слоя уже отпущены выше, и без этого
                // Key/Mouse/Chord не нажимались до пере-нажатия.
                let mut eff_pressed = pressed;
                let mut eff_was = if layer_changed { false } else { was_pressed };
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
                            self.pulse_until[i] = now_ms.saturating_add(50);
                        }
                        eff_pressed =
                            fired || (self.pulse_until[i] != 0 && now_ms < self.pulse_until[i]);
                        eff_was = self.prev_effective[i];
                        self.prev_effective[i] = eff_pressed;
                    }
                }
                let mut exec_state = ActionExecState {
                    toggle_latched: self.toggle_latched[i],
                    turbo_on: self.turbo_on[i],
                    turbo_last_flip: self.turbo_last_flip[i],
                    turbo_blocked: self.turbo_blocked[i],
                };
                {
                    let mut ctx = ActionExecCtx {
                        profile: &self.profile,
                        out_buttons: &mut out_buttons,
                        key_owners: &mut self.key_owners,
                        mouse_owners: &mut self.mouse_owners,
                        key_events: &mut key_events,
                        mouse_events: &mut mouse_events,
                        combo_players: &mut self.combo_players,
                        radial: &mut self.radial,
                        gyro_master_on: &mut self.gyro_master_on,
                        radial_fire: &mut radial_fire,
                    };
                    execute_action(
                        &mut ctx,
                        action,
                        &mut exec_state,
                        Owner::Layer(i),
                        RadialSource::Button(i),
                        eff_pressed,
                        eff_was,
                        now_ms,
                        input.rx,
                        input.ry,
                    );
                }
                self.toggle_latched[i] = exec_state.toggle_latched;
                self.turbo_on[i] = exec_state.turbo_on;
                self.turbo_last_flip[i] = exec_state.turbo_last_flip;
                self.turbo_blocked[i] = exec_state.turbo_blocked;
                // Дополнительные привязки активаторов этой кнопки: каждая
                // со своим детектором, импульсом 50 мс и действием.
                for (bi, binding) in layer.activator_bindings.iter().enumerate() {
                    if parse_button(&binding.button) != Some(*flag) {
                        continue;
                    }
                    let cfg = ActivatorConfig {
                        kind: binding.kind,
                        window_ms: binding.window_ms,
                        long_ms: binding.long_ms,
                    };
                    let st = self
                        .binding_states
                        .entry((active_layer_idx, bi))
                        .or_default();
                    if st
                        .detector
                        .as_ref()
                        .map(|a| a.config() != cfg)
                        .unwrap_or(true)
                    {
                        st.detector = Some(Activator::new(cfg));
                    }
                    let fired = st
                        .detector
                        .as_mut()
                        .map(|a| a.update(pressed, now_ms))
                        .unwrap_or(false);
                    if fired {
                        st.pulse_until = now_ms.saturating_add(50);
                    }
                    let b_pressed = fired || (st.pulse_until != 0 && now_ms < st.pulse_until);
                    let b_was = if layer_changed {
                        false
                    } else {
                        st.prev_effective
                    };
                    st.prev_effective = b_pressed;
                    let mut ctx = ActionExecCtx {
                        profile: &self.profile,
                        out_buttons: &mut out_buttons,
                        key_owners: &mut self.key_owners,
                        mouse_owners: &mut self.mouse_owners,
                        key_events: &mut key_events,
                        mouse_events: &mut mouse_events,
                        combo_players: &mut self.combo_players,
                        radial: &mut self.radial,
                        gyro_master_on: &mut self.gyro_master_on,
                        radial_fire: &mut radial_fire,
                    };
                    execute_action(
                        &mut ctx,
                        &binding.action,
                        &mut st.exec,
                        Owner::Binding(active_layer_idx, bi),
                        RadialSource::Binding(active_layer_idx, bi),
                        b_pressed,
                        b_was,
                        now_ms,
                        input.rx,
                        input.ry,
                    );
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
        self.apply_radial_pulse(now_ms, &mut out_buttons, &mut key_events, &mut mouse_events);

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
                        // Аудит 2026-12-10: кнопка пада удерживается состоянием
                        // combo_held_buttons, а не одним кадром события —
                        // иначе `PressButton, Pause, ReleaseButton` теряла
                        // кнопку на всей паузе. Применяется ниже каждый кадр.
                        if let Some(flag) = parse_button(&code) {
                            if !self.combo_held_buttons.contains(&(idx, flag)) {
                                self.combo_held_buttons.push((idx, flag));
                            }
                        }
                    }
                    ComboEvent::ReleaseButton { code } => {
                        if let Some(flag) = parse_button(&code) {
                            self.combo_held_buttons
                                .retain(|(owner, held)| !(*owner == idx && *held == flag));
                        }
                    }
                    ComboEvent::PressKey { code } => {
                        press_held(
                            &mut self.key_owners,
                            &code,
                            Owner::Combo(idx),
                            &mut key_events,
                        );
                    }
                    ComboEvent::ReleaseKey { code } => {
                        release_held(
                            &mut self.key_owners,
                            &code,
                            Owner::Combo(idx),
                            &mut key_events,
                        );
                    }
                    ComboEvent::PressMouse { button } => {
                        press_held(
                            &mut self.mouse_owners,
                            &button,
                            Owner::Combo(idx),
                            &mut mouse_events,
                        );
                    }
                    ComboEvent::ReleaseMouse { button } => {
                        release_held(
                            &mut self.mouse_owners,
                            &button,
                            Owner::Combo(idx),
                            &mut mouse_events,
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
                // Удержанные кнопки пада снимаем ПОСЛЕ применения ниже:
                // комбо, завершившееся в этом кадре на PressButton, обязано
                // показать кнопку в этом кадре и убрать в следующем.
                release_owner(&mut self.key_owners, Owner::Combo(idx), &mut key_events);
                release_owner(&mut self.mouse_owners, Owner::Combo(idx), &mut mouse_events);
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
        // Удержанные комбо-кнопки пада — в выходной пад каждый кадр.
        for (_, flag) in &self.combo_held_buttons {
            out_buttons.insert(*flag);
        }
        // Теперь снимаем удержанные кнопки завершившихся комбо.
        {
            let running: Vec<usize> = self
                .combo_players
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.as_ref().map(|p| p.is_running()).unwrap_or(false))
                .map(|(idx, _)| idx)
                .collect();
            self.combo_held_buttons
                .retain(|(owner, _)| running.contains(owner));
        }

        // Привязки вибрации поверх маппингов (паттерны): после комбо,
        // вне заимствования активного слоя. Поток rumble_events — общий
        // с комбо к микшеру демона.
        self.process_rumble_bindings(
            input.buttons,
            now_ms,
            active_layer_idx,
            layer_changed,
            &mut rumble_events,
        );

        // Зоны стиков/триггеров (p4-4): величина по сырому вводу, до
        // deadzone и кривой (посчитана в начале кадра выше — Shift зоны
        // нужен активному слою). Вход в зону = нажатие маппингов,
        // выход = отпускание. Владелец — глобальный индекс зоны.
        let mut zone_radial_fire = false;
        // Перезахват списка зон: ранний borrow выше нужен только
        // Shift-расчёту; иначе он жил бы через fire_radial кадра.
        let zone_lists = [
            &self.profile.analog.left_stick.zones,
            &self.profile.analog.right_stick.zones,
            &self.profile.analog.left_trigger.zones,
            &self.profile.analog.right_trigger.zones,
        ];
        let mut zone_idx = 0usize;
        for (src, zones) in zone_lists.iter().enumerate() {
            for zone in zones.iter() {
                // Стики — с учётом направления отклонения, триггеры — только
                // величина. Гистерезис (P2-1): вход по обычным границам,
                // выход за расширенные — дрожание на границе не щёлкает зоной.
                let active = self.zone_active_now(zone_idx, src, zone, &mags, &stick_xy);
                if let Some(h) = self.zone_hyst.get_mut(zone_idx) {
                    *h = active;
                }
                let owner = Owner::Zone(zone_idx);
                for (map_idx, mapping) in zone.mappings.iter().enumerate() {
                    let prev_active = self
                        .zone_prev_active
                        .insert((zone_idx, map_idx), active)
                        .unwrap_or(false);
                    let entered = active && !prev_active;
                    let exited = !active && prev_active;
                    match parse_zone_action(mapping) {
                        Some(ZoneAction::Hold(t)) => apply_zone_hold_target(
                            t.kind,
                            t.code,
                            active,
                            entered,
                            exited,
                            owner,
                            &mut out_buttons,
                            &mut self.key_owners,
                            &mut self.mouse_owners,
                            &mut key_events,
                            &mut mouse_events,
                        ),
                        // Повтор по времени — назначением Turbo:
                        // `turbo:<rate_hz>:<key|button|mouse>:<код>`.
                        Some(ZoneAction::Turbo { rate_hz, target }) => {
                            // После release_held turbo-маппинг молчит,
                            // пока стик не выйдет из зоны и не войдёт снова.
                            if self.zone_suppressed.contains(&(zone_idx, map_idx)) {
                                self.zone_turbo
                                    .insert((zone_idx, map_idx), (false, u64::MAX));
                            } else {
                                let rate = rate_hz.clamp(1, 50) as u64;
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
                                match target.kind {
                                    "key" => {
                                        if on {
                                            press_held(
                                                &mut self.key_owners,
                                                target.code,
                                                owner,
                                                &mut key_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.key_owners,
                                                target.code,
                                                owner,
                                                &mut key_events,
                                            );
                                        }
                                    }
                                    "button" => {
                                        if on {
                                            if let Some(flag) = parse_button(target.code) {
                                                out_buttons.insert(flag);
                                            }
                                        }
                                    }
                                    "mouse" => {
                                        if on {
                                            press_held(
                                                &mut self.mouse_owners,
                                                target.code,
                                                owner,
                                                &mut mouse_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.mouse_owners,
                                                target.code,
                                                owner,
                                                &mut mouse_events,
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        // Toggle зоны: вход в зону переворачивает защёлку;
                        // включённая цель остаётся нажатой и вне зоны.
                        Some(ZoneAction::Toggle { target }) => {
                            if entered {
                                let on = {
                                    let latch = self
                                        .zone_toggle
                                        .entry((zone_idx, map_idx))
                                        .or_insert(false);
                                    *latch = !*latch;
                                    *latch
                                };
                                match target.kind {
                                    "key" => {
                                        if on {
                                            press_held(
                                                &mut self.key_owners,
                                                target.code,
                                                owner,
                                                &mut key_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.key_owners,
                                                target.code,
                                                owner,
                                                &mut key_events,
                                            );
                                        }
                                    }
                                    "mouse" => {
                                        if on {
                                            press_held(
                                                &mut self.mouse_owners,
                                                target.code,
                                                owner,
                                                &mut mouse_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.mouse_owners,
                                                target.code,
                                                owner,
                                                &mut mouse_events,
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            if target.kind == "button"
                                && self
                                    .zone_toggle
                                    .get(&(zone_idx, map_idx))
                                    .copied()
                                    .unwrap_or(false)
                            {
                                if let Some(flag) = parse_button(target.code) {
                                    out_buttons.insert(flag);
                                }
                            }
                        }
                        // Комбо зоны: все цели удерживаются, пока зона активна.
                        Some(ZoneAction::Chord(payload)) => {
                            for part in payload.split('+') {
                                if let Some(t) = parse_zone_target(part) {
                                    apply_zone_hold_target(
                                        t.kind,
                                        t.code,
                                        active,
                                        entered,
                                        exited,
                                        owner,
                                        &mut out_buttons,
                                        &mut self.key_owners,
                                        &mut self.mouse_owners,
                                        &mut key_events,
                                        &mut mouse_events,
                                    );
                                }
                            }
                        }
                        // Макрос зоны: старт по входу в зону (как кнопка).
                        Some(ZoneAction::Combo(name)) => {
                            if entered {
                                if let Some(idx) =
                                    self.profile.combos.iter().position(|c| c.name == name)
                                {
                                    let combo = self.profile.combos[idx].clone();
                                    let slot = &mut self.combo_players[idx];
                                    if slot.is_none() {
                                        *slot = Some(ComboPlayer::new(combo));
                                    }
                                    if let Some(player) = slot.as_mut() {
                                        if !player.is_running() {
                                            player.start(now_ms);
                                        }
                                    }
                                }
                            }
                        }
                        // Shift зоны учтён в начале кадра (активный слой).
                        Some(ZoneAction::Shift(_)) => {}
                        // Radial зоны: открыто в зоне, сектор — правый стик,
                        // действие сектора импульсом при выходе из зоны.
                        Some(ZoneAction::Radial(menu)) => {
                            let source = RadialSource::Zone(zone_idx, map_idx);
                            if entered
                                && self
                                    .profile
                                    .radial_menus
                                    .iter()
                                    .any(|m| m.name.as_str() == menu)
                            {
                                self.radial = Some(RadialOpen {
                                    menu: menu.to_string(),
                                    source,
                                    selected: None,
                                });
                            }
                            if active {
                                if let Some(open) = self.radial.as_mut() {
                                    if open.source == source {
                                        let count = self
                                            .profile
                                            .radial_menus
                                            .iter()
                                            .find(|m| m.name.as_str() == menu)
                                            .map(|m| m.sectors.len())
                                            .unwrap_or(0);
                                        open.selected = sector_from_stick(
                                            input.rx as f32 / 32768.0,
                                            input.ry as f32 / 32768.0,
                                            count,
                                        );
                                    }
                                }
                            } else if exited
                                && self.radial.as_ref().map(|o| o.source) == Some(source)
                            {
                                zone_radial_fire = true;
                            }
                        }
                        Some(ZoneAction::GyroToggle) if entered => {
                            self.gyro_master_on =
                                Some(!self.gyro_master_on.unwrap_or(self.profile.gyro.enabled));
                        }
                        Some(ZoneAction::GyroOn) if entered => {
                            self.gyro_master_on = Some(true);
                        }
                        Some(ZoneAction::GyroOff) if entered => {
                            self.gyro_master_on = Some(false);
                        }
                        // Gyro-действия вне фронты входа ничего не делают.
                        Some(_) => {}
                        None => {}
                    }
                    if !active {
                        self.zone_suppressed.remove(&(zone_idx, map_idx));
                    }
                }
                zone_idx += 1;
            }
        }
        // Radial зоны запускается при выходе из зоны (цикл зон выше по
        // кадру, чем обработка импульсов кнопок) — импульс применяем здесь.
        if zone_radial_fire {
            self.fire_radial(now_ms);
            self.apply_radial_pulse(now_ms, &mut out_buttons, &mut key_events, &mut mouse_events);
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
        // Разрешённый enabled передаём процессору параметром — без клона
        // настроек на каждый кадр (аудит 2026-12-13, P2-2).
        let gyro_enabled = self.gyro_master_on.unwrap_or(gyro_settings.enabled);
        let gyro_out = self.gyro_processor.process(
            gyro_settings,
            pad.gyro,
            dt_ms,
            now_ms,
            gyro_active && gyro_enabled,
        );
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
            active_layer: self.active_layer_name.clone(),
            slot_request,
            shortcut_action,
            radial_menu,
            gyro_on: self.gyro_master_on.unwrap_or(self.profile.gyro.enabled),
        }
    }

    /// Привязки вибрации поверх маппингов (`Layer.rumble`): изолированная
    /// подсистема, не трогающая `Action::Combo`. Паттерн понижается до комбо
    /// и проигрывается `ComboPlayer`; события Rumble идут в `rumble_events`
    /// (тот же поток к микшеру демона, что у комбо). WhileHeld — старт по
    /// нажатию, стоп по отпусканию; Toggle — старт/стоп по нажатию. Стоп
    /// эмитит нулевой импульс, чтобы combo-слот микшера погас немедленно.
    /// Вызывается после блока заимствования активного слоя.
    fn process_rumble_bindings(
        &mut self,
        buttons: Buttons,
        now_ms: u64,
        active_layer_idx: usize,
        layer_changed: bool,
        rumble_events: &mut Vec<RumbleEvent>,
    ) {
        if !self.has_rumble_bindings {
            return;
        }
        // Смена слоя: гасим привязки прежнего слоя (источник может быть не
        // привязан в новом); фронт пересчитается с was=false.
        if layer_changed && !self.rumble_players.is_empty() {
            rumble_events.push(RumbleEvent::STOP);
            self.rumble_players.clear();
        }
        let prev = self.prev_buttons;
        let mut stopped = false;
        {
            let layer = &self.profile.layers[active_layer_idx];
            let patterns = &self.profile.rumble_patterns;
            for (name, binding) in &layer.rumble {
                let Some(flag) = parse_button(name) else {
                    continue;
                };
                let pressed = buttons.contains(flag);
                let was = !layer_changed && prev.contains(flag);
                let press_edge = pressed && !was;
                let release_edge = was && !pressed;
                if !press_edge && !release_edge {
                    continue;
                }
                let Some(pattern) = patterns.iter().find(|p| p.name == binding.pattern) else {
                    continue;
                };
                let canon = canonical_button_name(flag).unwrap_or(name.as_str());
                match binding.mode {
                    RumbleMode::WhileHeld => {
                        if press_edge {
                            let mut player = ComboPlayer::new(pattern.to_combo());
                            player.start(now_ms);
                            self.rumble_players.insert(canon.to_string(), player);
                        } else if release_edge {
                            if let Some(player) = self.rumble_players.get_mut(canon) {
                                if player.is_running() {
                                    player.stop();
                                    stopped = true;
                                }
                            }
                        }
                    }
                    RumbleMode::Toggle => {
                        if press_edge {
                            let running = self
                                .rumble_players
                                .get(canon)
                                .map(|p| p.is_running())
                                .unwrap_or(false);
                            if running {
                                if let Some(player) = self.rumble_players.get_mut(canon) {
                                    player.stop();
                                }
                                stopped = true;
                            } else {
                                let mut player = ComboPlayer::new(pattern.to_combo());
                                player.start(now_ms);
                                self.rumble_players.insert(canon.to_string(), player);
                            }
                        }
                    }
                }
            }
        }
        if stopped {
            // Нулевой импульс гасит combo-слот; активные плееры ниже
            // перезапишут его своими событиями в этом же кадре (демон
            // применяет rumble_events по порядку, последний выигрывает).
            rumble_events.push(RumbleEvent::STOP);
        }
        let mut finished: Vec<String> = Vec::new();
        for (key, player) in &mut self.rumble_players {
            if !player.is_running() {
                continue;
            }
            for ev in player.update(now_ms) {
                if let ComboEvent::Rumble {
                    left,
                    right,
                    left_trigger,
                    right_trigger,
                    duration_ms,
                } = ev
                {
                    rumble_events.push(RumbleEvent {
                        left,
                        right,
                        left_trigger,
                        right_trigger,
                        duration_ms,
                    });
                }
            }
            if !player.is_running() {
                finished.push(key.clone());
            }
        }
        for key in finished {
            self.rumble_players.remove(&key);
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
                activator_bindings: Vec::new(),
                rumble: Default::default(),
            }],
            analog: Default::default(),
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            radial_menus: Default::default(),
            rumble_patterns: Default::default(),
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
                activator_bindings: Vec::new(),
                rumble: Default::default(),
            }],
            analog: Default::default(),
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            radial_menus: Default::default(),
            rumble_patterns: Default::default(),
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
                    activator_bindings: Vec::new(),
                    rumble: Default::default(),
                },
                Layer {
                    name: "aim".into(),
                    map: aim_map,
                    activators: Default::default(),
                    activator_bindings: Vec::new(),
                    rumble: Default::default(),
                },
            ],
            analog: Default::default(),
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            radial_menus: Default::default(),
            rumble_patterns: Default::default(),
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
        assert_eq!(&*out.active_layer, "aim");
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        let out = e.process(&state(Buttons::A), 10);
        assert_eq!(&*out.active_layer, "base");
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
                    activator_bindings: Vec::new(),
                    rumble: Default::default(),
                },
                Layer {
                    name: "aim".into(),
                    map: Default::default(),
                    activators: Default::default(),
                    activator_bindings: Vec::new(),
                    rumble: Default::default(),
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
        assert_eq!(&*out.active_layer, "aim");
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

    /// Профиль с паттерном вибрации и привязкой на RB (поверх пустого map).
    fn rumble_profile(mode: crate::rumble::RumbleMode, looped: bool) -> Profile {
        let mut p = profile_with(BTreeMap::new());
        p.rumble_patterns.push(crate::rumble::RumblePattern {
            name: "p".into(),
            steps: vec![
                crate::rumble::RumbleStep::Rumble {
                    left: 200,
                    right: 200,
                    left_trigger: 0,
                    right_trigger: 0,
                    duration_ms: 60,
                },
                crate::rumble::RumbleStep::Pause { ms: 40 },
            ],
            looped,
        });
        p.layers[0].rumble.insert(
            "RB".into(),
            crate::rumble::RumbleBinding {
                pattern: "p".into(),
                mode,
            },
        );
        p
    }

    fn rumble_pulses(out: &EngineOutput) -> usize {
        out.rumble_events.iter().filter(|e| e.left == 200).count()
    }

    #[test]
    fn rumble_while_held_starts_on_press_stops_on_release() {
        let mut e = Engine::new(rumble_profile(crate::rumble::RumbleMode::WhileHeld, true));
        // Нажатие — импульс вибрации.
        let out = e.process(&state(Buttons::RB), 0);
        assert_eq!(rumble_pulses(&out), 1);
        // Удержание — плеер активен, новых импульсов в этом кадре нет.
        let out = e.process(&state(Buttons::RB), 16);
        assert_eq!(rumble_pulses(&out), 0);
        // Отпускание — немедленный стоп (нулевой импульс).
        let out = e.process(&state(Buttons::empty()), 100);
        assert!(
            out.rumble_events.contains(&RumbleEvent::STOP),
            "стоп по отпусканию: {:?}",
            out.rumble_events
        );
        // После стопа вибрации нет.
        let out = e.process(&state(Buttons::empty()), 116);
        assert!(out.rumble_events.is_empty());
    }

    #[test]
    fn rumble_toggle_starts_on_press_stops_on_second_press() {
        let mut e = Engine::new(rumble_profile(crate::rumble::RumbleMode::Toggle, true));
        let out = e.process(&state(Buttons::RB), 0);
        assert_eq!(rumble_pulses(&out), 1);
        // Отпускание НЕ гасит toggle.
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(!out.rumble_events.contains(&RumbleEvent::STOP));
        // Повторное нажатие — стоп.
        let out = e.process(&state(Buttons::RB), 200);
        assert!(out.rumble_events.contains(&RumbleEvent::STOP));
    }

    #[test]
    fn rumble_looped_repeats_while_held() {
        let mut e = Engine::new(rumble_profile(crate::rumble::RumbleMode::WhileHeld, true));
        let mut pulses = 0;
        // Период паттерна 100 мс (60 вибрация + 40 пауза); держим RB ~256 мс.
        for t in (0..=256).step_by(16) {
            pulses += rumble_pulses(&e.process(&state(Buttons::RB), t));
        }
        assert!(pulses >= 3, "цикл должен повторяться: {pulses} импульсов");
    }

    #[test]
    fn rumble_non_looped_plays_once() {
        let mut p = rumble_profile(crate::rumble::RumbleMode::WhileHeld, false);
        // Один импульс без паузы: плеер завершается после длительности.
        p.rumble_patterns[0].steps = vec![crate::rumble::RumbleStep::Rumble {
            left: 200,
            right: 200,
            left_trigger: 0,
            right_trigger: 0,
            duration_ms: 60,
        }];
        let mut e = Engine::new(p);
        let mut pulses = 0;
        for t in (0..=200).step_by(16) {
            pulses += rumble_pulses(&e.process(&state(Buttons::RB), t));
        }
        assert_eq!(pulses, 1, "не-looped паттерн играет один раз");
    }

    #[test]
    fn rumble_overlay_independent_of_action() {
        // RB → ЛКМ (обычный маппинг) + вибрация поверх: оба эффекта.
        let mut p = rumble_profile(crate::rumble::RumbleMode::WhileHeld, true);
        p.layers[0].map.insert(
            "RB".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::RB), 0);
        assert!(
            out.mouse_events
                .iter()
                .any(|m| m.button == "BTN_LEFT" && m.pressed),
            "ЛКМ нажат"
        );
        assert_eq!(rumble_pulses(&out), 1, "вибрация поверх маппинга");
    }

    #[test]
    fn rumble_set_profile_clears_players() {
        let mut e = Engine::new(rumble_profile(crate::rumble::RumbleMode::Toggle, true));
        let out = e.process(&state(Buttons::RB), 0);
        assert_eq!(rumble_pulses(&out), 1);
        // Смена профиля на пустой — привязки гасятся, вибрации нет.
        let _ = e.set_profile(profile_with(BTreeMap::new()));
        let out = e.process(&state(Buttons::empty()), 100);
        assert!(out.rumble_events.is_empty());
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

    /// Аудит 2026-12-13 (P2-1): дрожание на границе зоны в пределах
    /// гистерезиса не даёт press/release; выход за расширенную границу
    /// отпускает, повторный вход — по обычным границам.
    #[test]
    fn zone_hysteresis_holds_at_boundary_jitter() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.5,
            max: 0.8,
            mappings: vec!["key:KEY_W".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        // Вход: ~0.6.
        s.lx = 19661;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Дрожание ниже min, но в пределах гистерезиса (~0.49 >= 0.48):
        // зона удерживается, событий нет.
        s.lx = 16056;
        assert!(e.process(&s, 16).key_events.is_empty());
        s.lx = 19661;
        assert!(e.process(&s, 32).key_events.is_empty());
        // Выход за расширенную границу (~0.47 < 0.48) — отпускание.
        s.lx = 15401;
        let out = e.process(&s, 48);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        // ~0.49 всё ещё вне зоны: вход по обычным границам (>= 0.5).
        s.lx = 16056;
        assert!(e.process(&s, 64).key_events.is_empty());
        // Повторный вход.
        s.lx = 19661;
        let out = e.process(&s, 80);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Верхняя граница: ~0.81 (< 0.8 + 0.02) удерживает активную зону.
        s.lx = 26542;
        assert!(e.process(&s, 96).key_events.is_empty());
        // ~0.83 — выход за расширенную верхнюю границу.
        s.lx = 27197;
        let out = e.process(&s, 112);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    /// Аудит 2026-12-13 (P2-3): направление зоны триггера отклоняется
    /// валидацией, а не молча игнорируется движком.
    #[test]
    fn trigger_zone_direction_rejected_by_validation() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "aim".into(),
            min: 0.2,
            max: 0.8,
            mappings: vec!["key:KEY_W".into()],
            direction: crate::analog::ZoneDirection::Up,
        }];
        assert!(p.validate().is_err());
        p.analog.left_trigger.zones[0].direction = crate::analog::ZoneDirection::Any;
        assert!(p.validate().is_ok());
    }

    /// Аудит 2026-12-13 (P3-1): release_held (mute) сбрасывает Toggle-
    /// защёлки кнопок: после unmute удержанная кнопка не держит код,
    /// который был отпущен, и новое нажатие включает защёлку заново.
    #[test]
    fn toggle_latch_cleared_by_release_held() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Toggle {
                code: "KEY_R".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Mute: KEY_R отпущен, защёлка забыта.
        let batch = e.release_held();
        assert_eq!(batch.key_events.len(), 1);
        assert!(!batch.key_events[0].pressed);
        // M1 всё ещё зажат — код НЕ нажат (нет нового фронта).
        assert!(e.process(&state(Buttons::M1), 16).key_events.is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 32)
            .key_events
            .is_empty());
        // Новое нажатие — защёлка включается снова.
        let out = e.process(&state(Buttons::M1), 48);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
    }

    /// Аудит 2026-12-13 (P2-2): кэш цепочки Shift стабилен на сотне
    /// кадров с неизменными кнопками и пересчитывается при отпускании.
    #[test]
    fn shift_chain_cache_stable_across_frames() {
        let mut p = profile_with(BTreeMap::new());
        p.layers[0].map.insert(
            "M1".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        p.layers.push(Layer {
            name: "aim".into(),
            map: BTreeMap::from([(
                "M2".into(),
                Action::Shift {
                    layer: "deep".into(),
                },
            )]),
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        p.layers.push(Layer {
            name: "deep".into(),
            map: BTreeMap::from([(
                "A".into(),
                Action::Key {
                    code: "KEY_X".into(),
                },
            )]),
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let buttons = Buttons::M1 | Buttons::M2 | Buttons::A;
        let out = e.process(&state(buttons), 0);
        assert_eq!(&*out.active_layer, "deep");
        assert_eq!(out.key_events.len(), 1);
        for t in 1..100u64 {
            let out = e.process(&state(buttons), t * 16);
            assert_eq!(&*out.active_layer, "deep");
            assert!(out.key_events.is_empty());
        }
        // Отпускание M2 — возврат в aim, отпускание M1 — в базу.
        let out = e.process(&state(Buttons::M1 | Buttons::A), 1600);
        assert_eq!(&*out.active_layer, "aim");
        let out = e.process(&state(Buttons::A), 1616);
        assert_eq!(&*out.active_layer, "base");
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
    fn zone_toggle_key_latches_until_next_entry() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "tg".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["toggle:key:KEY_R".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Вышли из зоны — защёлка держит клавишу, событий нет.
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.key_events.is_empty());
        // Новый вход в зону — отпускание.
        let out = e.process(&s, 32);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 48);
        assert!(out.key_events.is_empty());
        // Третий вход снова включает.
        let out = e.process(&s, 64);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
    }

    #[test]
    fn zone_toggle_button_latches_pad_button() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.right_trigger.zones = vec![crate::analog::AnalogZone {
            name: "tg".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["toggle:button:A".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.rt = 200;
        assert!(e.process(&s, 0).pad.buttons.contains(Buttons::A));
        // Вне зоны защёлка продолжает держать кнопку пада.
        assert!(e
            .process(&state(Buttons::empty()), 16)
            .pad
            .buttons
            .contains(Buttons::A));
        // Повторный вход выключает.
        assert!(!e.process(&s, 32).pad.buttons.contains(Buttons::A));
        assert!(!e
            .process(&state(Buttons::empty()), 48)
            .pad
            .buttons
            .contains(Buttons::A));
    }

    #[test]
    fn zone_chord_holds_all_targets() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "ch".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["chord:key:KEY_LEFTCTRL+key:KEY_C+button:A+mouse:BTN_LEFT".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.ly = -20000;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events.iter().all(|k| k.pressed));
        assert_eq!(out.mouse_events.len(), 1);
        assert!(out.mouse_events[0].pressed);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&s, 16);
        assert!(out.key_events.is_empty() && out.mouse_events.is_empty());
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events.iter().all(|k| !k.pressed));
        assert_eq!(out.mouse_events.len(), 1);
        assert!(!out.mouse_events[0].pressed);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn zone_combo_macro_starts_on_entry_and_restarts() {
        let mut p = profile_with(BTreeMap::new());
        p.combos.push(crate::combos::Combo {
            name: "reload".into(),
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
        });
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "mc".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["combo:reload".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        // Кадр входа: макрос только стартовал (плееры обновляются раньше зон).
        assert!(e.process(&s, 0).key_events.is_empty());
        let out = e.process(&s, 16);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        assert!(e.process(&s, 50).key_events.is_empty());
        let out = e.process(&s, 116);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        // Выход и повторный вход перезапускают макрос.
        let _ = e.process(&state(Buttons::empty()), 132);
        let _ = e.process(&s, 148);
        let out = e.process(&s, 164);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
    }

    #[test]
    fn zone_shift_layer_activates_while_in_zone() {
        let mut p = two_layer_profile();
        p.layers[0].map.clear();
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "sh".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["shift:aim".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::A);
        s.lt = 200;
        let out = e.process(&s, 0);
        assert_eq!(&*out.active_layer, "aim");
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(out.key_events[0].pressed);
        // Триггер ещё в зоне — слой aim держится.
        let out = e.process(&s, 16);
        assert_eq!(&*out.active_layer, "aim");
        assert!(out.key_events.is_empty());
        // Вышли из зоны — база, клавиша слоя отпущена сменой слоя.
        s.lt = 0;
        let out = e.process(&s, 32);
        assert_eq!(&*out.active_layer, "base");
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn zone_radial_fires_sector_on_exit() {
        let mut p = profile_with(BTreeMap::new());
        p.radial_menus.push(crate::profile::RadialMenu {
            name: "menu1".into(),
            sectors: vec![
                crate::profile::RadialSector {
                    label: "up".into(),
                    target: "key:KEY_1".into(),
                },
                crate::profile::RadialSector {
                    label: "right".into(),
                    target: "key:KEY_2".into(),
                },
                crate::profile::RadialSector {
                    label: "down".into(),
                    target: "key:KEY_3".into(),
                },
                crate::profile::RadialSector {
                    label: "left".into(),
                    target: "key:KEY_4".into(),
                },
            ],
        });
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "rd".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["radial:menu1".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lt = 200;
        s.rx = 20000;
        let out = e.process(&s, 0);
        let snap = out.radial_menu.expect("меню открыто в зоне триггера");
        assert_eq!(snap.name, "menu1");
        assert_eq!(snap.selected, Some(1));
        assert!(out.key_events.is_empty());
        // Выход из зоны стреляет сектор вправо импульсом в этом же кадре.
        s.lt = 0;
        let out = e.process(&s, 16);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_2");
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 32);
        assert!(out.key_events.is_empty());
        // Импульс (80 мс) истёк — клавиша отпущена.
        let out = e.process(&state(Buttons::empty()), 120);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn zone_gyro_actions_fire_on_entry() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "gon".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["gyro_on".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        p.analog.right_trigger.zones = vec![crate::analog::AnalogZone {
            name: "goff".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["gyro_off".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        assert!(!e.process(&state(Buttons::empty()), 0).gyro_on);
        let mut s = state(Buttons::empty());
        s.lt = 200;
        assert!(e.process(&s, 16).gyro_on);
        // Вне зоны главный выключатель не меняется.
        assert!(e.process(&state(Buttons::empty()), 32).gyro_on);
        let mut s = state(Buttons::empty());
        s.rt = 200;
        assert!(!e.process(&s, 48).gyro_on);
    }

    #[test]
    fn multiple_activator_bindings_fire_different_actions() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        let mut p = profile_with(map);
        p.layers[0].activator_bindings = vec![
            crate::profile::ActivatorBinding {
                button: "M1".into(),
                kind: crate::activators::ActivatorKind::Double,
                window_ms: 300,
                long_ms: 500,
                action: Action::Key {
                    code: "KEY_R".into(),
                },
            },
            crate::profile::ActivatorBinding {
                button: "M1".into(),
                kind: crate::activators::ActivatorKind::Long,
                window_ms: 300,
                long_ms: 500,
                action: Action::Key {
                    code: "KEY_T".into(),
                },
            },
        ];
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        let mut e = Engine::new(p);
        let pressed_keys = |out: &EngineOutput| {
            out.key_events
                .iter()
                .filter(|k| k.pressed)
                .map(|k| k.code.clone())
                .collect::<Vec<_>>()
        };
        // Обычное нажатие: только основное действие.
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(pressed_keys(&out), vec!["KEY_A".to_string()]);
        let out = e.process(&state(Buttons::empty()), 10);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        // Двойное нажатие: основное + импульс привязки Double.
        let out = e.process(&state(Buttons::M1), 100);
        assert_eq!(
            pressed_keys(&out),
            vec!["KEY_A".to_string(), "KEY_R".to_string()]
        );
        let out = e.process(&state(Buttons::empty()), 110);
        // Основное отпущено, импульс KEY_R ещё жив (до 150).
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_A");
        assert!(!out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 150);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(!out.key_events[0].pressed);
        // Длинное нажатие: основное, затем импульс привязки Long.
        let out = e.process(&state(Buttons::M1), 200);
        assert_eq!(pressed_keys(&out), vec!["KEY_A".to_string()]);
        assert!(e.process(&state(Buttons::M1), 699).key_events.is_empty());
        let out = e.process(&state(Buttons::M1), 700);
        assert_eq!(pressed_keys(&out), vec!["KEY_T".to_string()]);
        let out = e.process(&state(Buttons::M1), 760);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_T");
        assert!(!out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 800);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_A");
    }

    #[test]
    fn activator_binding_toggle_latches_independently() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        let mut p = profile_with(map);
        p.layers[0].activator_bindings = vec![crate::profile::ActivatorBinding {
            button: "M1".into(),
            kind: crate::activators::ActivatorKind::Double,
            window_ms: 300,
            long_ms: 500,
            action: Action::Toggle {
                code: "BTN_SOUTH".into(),
            },
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let _ = e.process(&state(Buttons::M1), 0);
        let _ = e.process(&state(Buttons::empty()), 10);
        // Двойное нажатие включает защёлку кнопки A.
        let out = e.process(&state(Buttons::M1), 100);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 110);
        assert!(out.pad.buttons.contains(Buttons::A));
        // Второе двойное выключает.
        let _ = e.process(&state(Buttons::M1), 200);
        let _ = e.process(&state(Buttons::empty()), 210);
        let out = e.process(&state(Buttons::M1), 300);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn activator_binding_combo_starts_on_double() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Button {
                code: "none".into(),
            },
        );
        let mut p = profile_with(map);
        p.combos.push(crate::combos::Combo {
            name: "c".into(),
            steps: vec![
                crate::combos::ComboStep::PressKey {
                    code: "KEY_V".into(),
                },
                crate::combos::ComboStep::Pause { ms: 50 },
                crate::combos::ComboStep::ReleaseKey {
                    code: "KEY_V".into(),
                },
            ],
            repeat: 1,
        });
        p.layers[0].activator_bindings = vec![crate::profile::ActivatorBinding {
            button: "M1".into(),
            kind: crate::activators::ActivatorKind::Double,
            window_ms: 300,
            long_ms: 500,
            action: Action::Combo { name: "c".into() },
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        assert!(e.process(&state(Buttons::M1), 0).key_events.is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 10)
            .key_events
            .is_empty());
        // Двойное нажатие запускает макрос в этом же кадре.
        let out = e.process(&state(Buttons::M1), 100);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_V");
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::M1), 150);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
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
        p.stick_to_mouse.right.enabled = true;
        p.stick_to_mouse.right.deadzone = 0.0;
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

    // --- Регрессии аудита 2026-12-10, этап 1 ---

    #[test]
    fn two_layer_sources_same_key_hold_independently() {
        // Аудит P1: Owner::Layer без индекса источника — отпускание M1
        // отпускало KEY_W при зажатой M2.
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_W".into(),
            },
        );
        map.insert(
            "M2".into(),
            Action::Key {
                code: "KEY_W".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1 | Buttons::M2), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::M2), 16);
        assert!(out.key_events.is_empty(), "M1 отпущен, M2 держит KEY_W");
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn two_layer_sources_same_mouse_button_hold_independently() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        map.insert(
            "M2".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1 | Buttons::M2), 0);
        assert_eq!(out.mouse_events.len(), 1);
        let out = e.process(&state(Buttons::M1), 16);
        assert!(out.mouse_events.is_empty());
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.mouse_events.len(), 1);
        assert!(!out.mouse_events[0].pressed);
    }

    #[test]
    fn same_frame_release_before_zone_press_stays_ordered() {
        // Аудит P1: смена слоя отпускает KEY_R, зона в том же кадре жмёт
        // KEY_R — порядок press-потом-release убивал код до повторного входа.
        let mut base = BTreeMap::new();
        base.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        base.insert(
            "C".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let mut p = profile_with(base);
        p.layers.push(Layer {
            name: "aim".into(),
            map: Default::default(),
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["key:KEY_R".into()],
            direction: Default::default(),
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let mut s = state(Buttons::M1 | Buttons::C);
        s.lx = 20000;
        let out = e.process(&s, 16);
        let r_events: Vec<bool> = out
            .key_events
            .iter()
            .filter(|ev| ev.code == "KEY_R")
            .map(|ev| ev.pressed)
            .collect();
        assert_eq!(r_events, vec![false, true], "release до press зоны");
    }

    #[test]
    fn combo_button_held_through_pause() {
        // Аудит P1: PressButton жил один кадр события и пропадал на Pause.
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::Combo { name: "hit".into() });
        let combo = crate::combos::Combo {
            name: "hit".into(),
            steps: vec![
                crate::combos::ComboStep::PressButton { code: "A".into() },
                crate::combos::ComboStep::Pause { ms: 100 },
                crate::combos::ComboStep::ReleaseButton { code: "A".into() },
            ],
            repeat: 1,
        };
        let mut e = Engine::new(profile_with_combo(map, combo));
        let out = e.process(&state(Buttons::M1), 0);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 50);
        assert!(
            out.pad.buttons.contains(Buttons::A),
            "кнопка удерживается на паузе"
        );
        let out = e.process(&state(Buttons::empty()), 100);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn double_activator_gates_turbo_and_toggle() {
        // Аудит P1: Double+Turbo стартовал с первого клика (сырой пресс).
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Turbo {
                code: "BTN_SOUTH".into(),
                rate_hz: 10,
            },
        );
        map.insert(
            "M2".into(),
            Action::Toggle {
                code: "KEY_R".into(),
            },
        );
        let mut p = profile_with(map);
        let dbl = crate::activators::ActivatorConfig {
            kind: crate::activators::ActivatorKind::Double,
            window_ms: 300,
            long_ms: 500,
        };
        p.layers[0].activators.insert("M1".into(), dbl);
        p.layers[0].activators.insert("M2".into(), dbl);
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        // Одиночные клики не должны ничего запускать.
        let out = e.process(&state(Buttons::M1), 0);
        assert!(!out.pad.buttons.contains(Buttons::A));
        let _ = e.process(&state(Buttons::empty()), 16);
        let out = e.process(&state(Buttons::M2), 32);
        assert!(out.key_events.is_empty());
        let _ = e.process(&state(Buttons::empty()), 48);
        // Вторые клики в окне — активатор срабатывает.
        let out = e.process(&state(Buttons::M1), 64);
        assert!(out.pad.buttons.contains(Buttons::A), "турбо после Double");
        let out = e.process(&state(Buttons::M2), 80);
        assert!(
            out.key_events
                .iter()
                .any(|ev| ev.code == "KEY_R" && ev.pressed),
            "toggle после Double"
        );
    }

    #[test]
    fn nested_shift_works_and_shift_source_not_in_pad() {
        // Аудит P1: Shift работал только из базового слоя; кнопка Shift
        // протекала в виртуальный пад в сдвинутом слое.
        let mut base = BTreeMap::new();
        base.insert(
            "C".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let mut aim = BTreeMap::new();
        aim.insert(
            "M2".into(),
            Action::Shift {
                layer: "deep".into(),
            },
        );
        let mut deep = BTreeMap::new();
        deep.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        let mut p = profile_with(base);
        p.layers.push(Layer {
            name: "aim".into(),
            map: aim,
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        p.layers.push(Layer {
            name: "deep".into(),
            map: deep,
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::C), 0);
        assert_eq!(&*out.active_layer, "aim");
        assert!(!out.pad.buttons.contains(Buttons::C), "Shift не в паде");
        let out = e.process(&state(Buttons::C | Buttons::M2), 16);
        assert_eq!(&*out.active_layer, "deep");
        assert!(!out.pad.buttons.contains(Buttons::C));
        assert!(!out.pad.buttons.contains(Buttons::M2));
        let out = e.process(&state(Buttons::C | Buttons::M2 | Buttons::M1), 32);
        assert_eq!(&*out.active_layer, "deep");
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_R" && ev.pressed));
    }

    #[test]
    fn held_button_reapplied_in_new_layer() {
        // Аудит P1: A зажата в базе, Shift в слой A->KEY_X — KEY_X не
        // нажимался до пере-нажатия.
        let mut base = BTreeMap::new();
        base.insert(
            "A".into(),
            Action::Key {
                code: "KEY_W".into(),
            },
        );
        base.insert(
            "C".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let mut aim = BTreeMap::new();
        aim.insert(
            "A".into(),
            Action::Key {
                code: "KEY_X".into(),
            },
        );
        let mut p = profile_with(base);
        p.layers.push(Layer {
            name: "aim".into(),
            map: aim,
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::A), 0);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_W" && ev.pressed));
        let out = e.process(&state(Buttons::A | Buttons::C), 16);
        assert_eq!(&*out.active_layer, "aim");
        let pressed: Vec<&str> = out
            .key_events
            .iter()
            .filter(|ev| ev.pressed)
            .map(|ev| ev.code.as_str())
            .collect();
        assert_eq!(pressed, vec!["KEY_X"]);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_W" && !ev.pressed));
    }

    #[test]
    fn set_profile_seeds_detectors_with_held_chord() {
        // Аудит P1: смена профиля при удержанной хорде повторно
        // срабатывала шорткат/слот каждый кадр.
        let mut p = profile_with(BTreeMap::new());
        p.shortcuts = vec![crate::layers::Shortcut {
            buttons: vec!["LB".into(), "RB".into()],
            action: "slot:2".into(),
        }];
        let mut e = Engine::new(p.clone());
        let out = e.process(&state(Buttons::LB | Buttons::RB), 0);
        assert_eq!(out.slot_request, Some(2));
        e.set_profile(p);
        let out = e.process(&state(Buttons::LB | Buttons::RB), 16);
        assert_eq!(out.slot_request, None);
        assert_eq!(out.shortcut_action, None);
        let _ = e.process(&state(Buttons::empty()), 32);
        let out = e.process(&state(Buttons::LB | Buttons::RB), 48);
        assert_eq!(out.slot_request, Some(2));
    }

    #[test]
    fn release_held_silences_zones_and_turbo_until_repress() {
        // Аудит P1: release_held отпускал владельцев, а зоны/турбо
        // следующим кадром жали свои коды снова.
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Turbo {
                code: "KEY_R".into(),
                rate_hz: 10,
            },
        );
        let mut p = profile_with(map);
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["key:KEY_W".into()],
            direction: Default::default(),
        }];
        let held = DeviceState {
            buttons: Buttons::M1,
            lx: 20000,
            ..DeviceState::default()
        };
        let mut e = Engine::new(p);
        let out = e.process(&held, 0);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_R" && ev.pressed));
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_W" && ev.pressed));
        let batch = e.release_held();
        assert_eq!(batch.key_events.len(), 2);
        assert!(batch.key_events.iter().all(|ev| !ev.pressed));
        // Тот же ввод следующим кадром — тишина.
        let out = e.process(&held, 16);
        assert!(
            out.key_events.is_empty(),
            "зоны/турбо не пережмут после mute"
        );
        // Отпустить всё и нажать снова — работает.
        let _ = e.process(&state(Buttons::empty()), 32);
        let out = e.process(&held, 48);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_R" && ev.pressed));
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_W" && ev.pressed));
    }

    #[test]
    fn alias_source_from_toml_is_canonicalized_and_works() {
        // Аудит P1: BTN_SOUTH проходил валидацию, но движок его не видел.
        let text = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[layers.map.BTN_SOUTH]\ntype = \"key\"\ncode = \"KEY_R\"\n";
        let p = Profile::from_toml(text).expect("валидный алиасный профиль");
        assert!(p.layers[0].map.contains_key("A"));
        assert!(!p.layers[0].map.contains_key("BTN_SOUTH"));
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::A), 0);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_R" && ev.pressed));
        // A и BTN_SOUTH одновременно — конфликт нормализации.
        let conflict = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[layers.map.A]\ntype = \"key\"\ncode = \"KEY_R\"\n[layers.map.BTN_SOUTH]\ntype = \"key\"\ncode = \"KEY_E\"\n";
        assert!(Profile::from_toml(conflict).is_err());
    }

    #[test]
    fn nan_input_is_sanitized_at_engine_boundary() {
        // Аудит P1: кадр с NaN gyro не должен отравлять процессор/пад.
        let mut p = profile_with(BTreeMap::new());
        p.gyro.enabled = true;
        p.gyro.target = crate::gyro::GyroTarget::Mouse;
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [f32::NAN, f32::INFINITY, 0.0];
        s.accel = [f32::NAN, 0.0, f32::NEG_INFINITY];
        let out = e.process(&s, 0);
        assert!(out.pad.gyro.iter().all(|v| v.is_finite()));
        assert!(out.pad.accel.iter().all(|v| v.is_finite()));
        assert!(out.mouse_move.0.abs() < 10_000 && out.mouse_move.1.abs() < 10_000);
        // Следующие валидные кадры работают как раньше.
        let mut total_dx = 0;
        for frame in 0..4 {
            let mut s = state(Buttons::empty());
            s.gyro = [0.0, 100.0, 0.0];
            total_dx += e.process(&s, 16 + frame * 16).mouse_move.0;
        }
        assert!(total_dx > 0, "gyro работает после битого кадра: {total_dx}");
    }

    #[test]
    fn backward_time_jump_is_clamped_without_spurious_events() {
        // Аудит P1: время в движке монотонно на уровне кадров.
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::Combo { name: "hit".into() });
        let combo = crate::combos::Combo {
            name: "hit".into(),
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
        let mut e = Engine::new(profile_with_combo(map, combo));
        let out = e.process(&state(Buttons::M1), 1000);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Скачок назад: никаких событий, паники нет.
        let out = e.process(&state(Buttons::empty()), 500);
        assert!(out.key_events.is_empty());
        // Дальше по времени пауза истекает штатно.
        let out = e.process(&state(Buttons::empty()), 1100);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }
}
