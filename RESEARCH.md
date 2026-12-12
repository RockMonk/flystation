# Исследование: альтернатива Flydigi Space Station для Linux (Vader 4 Pro)

Дата: 2026-12-01. Цель проекта: нативное Linux-приложение на Rust, заменяющее
Flydigi Space Station (конфигурация устройства) и reWASD (маппинг/макросы/гироскоп),
с основной целевой платформой **CachyOS (Arch)** и геймпадом **Flydigi Vader 4 Pro**.

> Легенда: ✅ — проверено по исходникам/документации; ⚠️ — требует проверки на железе
> (геймпад есть у нас, это часть Фазы 0 плана).

---

## 1. Железо: Flydigi Vader 4 Pro

- Холловские стики (регулируемое натяжение — механическое, не программное), холловские
  триггеры, механические ABXY, 4 задние кнопки **M1–M4**, дополнительные кнопки **C/Z**,
  6-осевой IMU (гироскоп + акселерометр), 2 вибромотора + **вибрация в триггерах**,
  RGB-подсветка, частота опроса до 1000 Гц (2.4G донгл / провод).
- Режимы подключения: XInput, DInput, Switch, Android, Bluetooth. Переключение —
  комбинациями кнопок (см. мануал; уточнить на железе ⚠️).
- MCU: WCH CH57x (у Vader 3 Pro — CH571, у Apex 4 — CH573). ✅ (flydigictl, PROTOCOL.md)

### USB-идентификаторы и режимы

| Режим | VID:PID | Что видно Linux | Источник |
|---|---|---|---|
| XInput (донгл/провод) | `045e:028e` | Xbox 360 pad, драйвер `xpad`; **доп. кнопки и gyro не видны** | ✅ flydigictl, Arch BBS |
| DInput / 2.4G донгл | `04b4:2412` (Cypress) | 4 HID-интерфейса; iface 2 — vendor-протокол (всё) | ✅ SDL, PROTOCOL.md |
| DInput провод | `04b4:2412` | то же, но vendor-поток ~500 Гц вместо 1000 | ✅ PROTOCOL.md (Apex 4) |
| Вариант `37d7:3001` | `37d7:3001` | iface 0, тот же V1-репорт `0x04` | ⚠️ padctl TOML; в SDL этого PID нет — выяснить, что это за режим/прошивка |
| Bluetooth | `0005:04b4:2412` | один HID-девайс, **vendor-коллекции нет** → gyro/вибро недоступны; стики знаковые (−128..127); передача только при изменении ввода | ✅ PROTOCOL.md (Apex 4); для V4P проверить ⚠️ |

SDL-константы (`src/joystick/usb_ids.h`): ✅
```c
USB_VENDOR_FLYDIGI_V1 = 0x04b4   // старое поколение (Vader 2/3/4, Apex 2/3/4, Direwolf)
USB_VENDOR_FLYDIGI_V2 = 0x37d7   // новое поколение (Apex 5/6, Vader 5)
USB_PRODUCT_FLYDIGI_V1_GAMEPAD = 0x2412
USB_PRODUCT_FLYDIGI_V2_APEX  = 0x2501  // Apex 5
USB_PRODUCT_FLYDIGI_V2_APEX6 = 0x2502
USB_PRODUCT_FLYDIGI_V2_VADER = 0x2401  // Vader 5 Pro
USB_USAGEPAGE_VENDOR_FLYDIGI = 0xFFA0
```

### HID-интерфейсы в DInput (`04b4:2412`) ✅ (PROTOCOL.md, измерения на Apex 4)

| Iface | Назначение | Содержимое |
|---|---|---|
| 0 | Gamepad | 9-байтовый репорт 500 Гц: стики 8-bit (X/Y/Z/Rz), 4-bit hat, 19 кнопок, Brake/Accelerator (аналоговые триггеры) |
| 1 | Mouse | молчит, пока не включён фирменный gyro-mouse режим |
| 2 | **Vendor, usage page `0xFFA0`** | 32-байтовый репорт `0x04`, 1000 Гц (донгл) / 500 Гц (провод) — **IMU и командный канал здесь** |
| 3 | Vendor, usage page `0xFFEE` | репорт `0x05`, 63 байта; не исследован (OTA?) |

Искать iface 2 по префиксу дескриптора `06 a0 ff`, а не по VID/PID (все интерфейсы
делят одни ID; команда, записанная не в тот интерфейс, молча игнорируется).

### Текущее состояние поддержки на Linux (декабрь 2026)

- **SDL**: драйвер `SDL_hidapi_flydigi.c` поддерживает Vader 4 Pro (PR #12874, май 2025):
  все кнопки incl. M1–M4/C/Z, gyro, accel, вибрация (в т.ч. триггерная). ✅
- **Steam**: бандлит собственный SDL — поддержка отстаёт; issue
  ValveSoftware/steam-for-linux#12103: V4P в DInput не детектится, C/Z не видны.
  Обходной путь — патч SDL + `bwrap` (проект vader5-pro-linux-fix, для V5P). ✅
- **Ядро**: `hid-flydigi` — патчи Denis Benato (v4/v5, сентябрь 2026), **только Vader 5
  Pro**, не в mainline. Конфликт с `xpad` решается ignore-таблицей в xpad. Steam в
  HID-режиме теряет gyro/доп. кнопки. ✅ (LWN)
- **Arch/CachyOS**: типичные проблемы — wireless DInput «виден, но ввод не идёт»,
  XInput не распознаётся; `xpad` занимает интерфейс (`LIBUSB_ERROR_BUSY`).
  Нерешённый тред на bbs.archlinux.org (в т.ч. пользователь CachyOS, окт 2025). ✅
- Вывод: **ни одно готовое решение не даёт полного Space Station + reWASD для V4P на
  Linux** — наша ниша подтверждается.

---

## 2. Протокол V1 («старый диалект») — Vader 4 Pro

Два поколения протокола Flydigi: `IsOldProtocol() = VendorId != 0x37D7` (их SDK).
V4P — V1. Framing общий для Apex 3/4, Vader 3/4, Direwolf 3/4; **масштабы сенсоров
индивидуальны для модели** и должны быть измерены. ✅

### Входной репорт `0x04`, 32 байта (iface 2)

SDL фильтрует: `data[0] == 0x04 && data[1] == 0xFE`. ✅

| Байты | Поле | Примечание |
|---|---|---|
| 0 | report id `0x04` | |
| 1 | маркер `0xFE` | в ответах на команды здесь НЕ `0xFE` |
| 7 | доп. кнопки | SDL: bit0=**C**, bit1=**Z**, bit2=M1, bit3=M2, bit4=M3, bit5=M4 ⚠️ (см. расхождение ниже) |
| 8 | bit3=**Home/Guide**; bit0='+' (переключает gyro-mouse, SDL не пробрасывает); bit4='−' (только Vader 2) | |
| 9 | bits0–3 = hat (1=Up, 2=Right, 4=Down, 8=Left); bit4=A, bit5=B, bit6=Back/Select, bit7=Y | ✅ SDL |
| 10 | bit0=X, bit1=Start, bit2=LB, bit3=RB, bit4=LT(digital), bit5=RT(digital), bit6=LS, bit7=RS | ✅ SDL |
| 11:12 | accel X, i16 LE | SDL: `values[0] = -raw` |
| 13:14 | accel Y, i16 LE | SDL: `values[2] = raw` |
| 15:16 | accel Z, i16 LE | SDL: `values[1] = raw`; **байт 15 = эхо команды в ответах** |
| 17 | Left stick X, u8, центр `0x7f` | |
| 18 | gyro **yaw low** | «разорванный» int16: low=18, high=20 |
| 19 | Left stick Y, u8 | |
| 20 | gyro **yaw high** | |
| 21 | Right stick X, u8 | |
| 22 | Right stick Y, u8 | |
| 23 | LT аналог, 0..255 | |
| 24 | RT аналог, 0..255 | |
| 26:27 | gyro **pitch**, i16 LE | |
| 29:30 | gyro **roll**, i16 LE | |

**⚠️ Расхождение карт кнопок.** SDL (протестирован, принят upstream): байт 7 —
C/Z = bits 0/1, M1..M4 = bits 2..5; байт 9 — A/B/Back/Y = bits 4..7; байт 10 —
X/Start/LB/RB/LT/RT/LS/RS = bits 0..7.
padctl TOML: байт 7 — M3/M4/M1/M2 = bits 0..3 (C/Z не мапит вовсе); байт 9 —
Y/B/A = bits 0/2/3, Select = 8.1; байт 10 — RS/LS/RT/LT/RB/LB/Start/X = bits 0..7.
Карты несовместимы; SDL согласуется с измерениями Apex 4 (mask `0x3C` для M1–M4).
**✅ Разрешено на железе (2026-12-01): карта SDL верна для Vader 4 Pro (DInput,
04b4:2412) — все 19 кнопок + hat подтверждены интерактивным тестом; карта padctl
неверна для этого экземпляра. См. `docs/PROTOCOL-V4P.md` и `v1::parse_buttons`.**

### Масштабы сенсоров (требуют измерения для V4P ⚠️)

SDL для Vader 4 Pro (и Vader 3 Pro): ✅ код, но точность под вопросом
- gyro: `raw * DEG2RAD(72000) / INT16_MAX` (pitch, yaw; знак −), roll: `DEG2RAD(1200)` (−)
  → ≈2.2 °/с за LSB для pitch/yaw и 0.037 для roll.
- accel: `raw * g/256` (т.е. 256 LSB/g).

Для сравнения, измерения Apex 4 (flydigi-apex4-linux): pitch 0.377 °/с/LSB,
yaw 0.400, roll 0.114; accel ~800 LSB/g (разные по осям!). SDL для Apex 4 даёт
0.389/0.389/0.107 — близко к измерениям. Значения SDL для V4P (72000/1200, 256 LSB/g)
расходятся с порядком величин Apex 4 и с утверждением PROTOCOL.md «Vader 3 Pro = 4096/g».
**Вывод: масштабы V4P измерить самим** (методика: эллипсоидная аппроксимация accel по
гравитации + якорение gyro поворотами на известные углы; инструменты есть в
flydigi-apex4-linux `tools/`). Знаки осей — эмпирически (SDL инвертирует pitch/yaw/roll).

### Частоты и поведение потока ✅

- Донгл: IMU 1000 Гц; провод: ~500 Гц (SDL + PROTOCOL.md).
- **IMU стримится безусловно**, команда включения не нужна (опровергнуто старое
  убеждение SDL issue #10161). Наблюдался случай «поток замер на минуты» — драйвер
  должен уметь переинициализацию.
- После подключения пад отвечает на команды ДО начала стрима — дать несколько секунд.
- Bluetooth: vendor-интерфейса нет → gyro/вибро недоступны; передача только при
  изменении ввода; `HIDIOCGINPUT` возвращает нули (~315 мс). Для V4P проверить ⚠️.

### Командный канал (V1) ✅

Запись: 12 байт `[0x05, cmd, args...]` в **iface 2** (vendor).
Ответ: НЕ отдельный репорт — приходит в том же потоке `0x04`, распознаётся по **эхо команды в байте 15**
(и `data[1] != 0xFE`).

| Команда | Назначение | Формат |
|---|---|---|
| `0xEC` (236) | device info | запрос `[05 EC 00×10]`; ответ ниже |
| `0x0F` (15) | вибрация | `[05 0F left right lt rt]` (0..255; SDL шлёт 6 байт, incl. триггерные моторы) |
| `0x11` (17) | версия донгла | ответ: `p[0]=4, p[1]=17`, 2 байта версии |
| `0xEB` (235), `0xEA` (234), `0xE7` (231), `0xE5` (229), `0x33` (51) | передача config-блобов (чтение/запись профилей и LED) | точные роли — в исходниках flydigictl `pkg/flydigi/protocol/dinput/` ⚠️ |

Ответ на `0xEC` (измерено на Apex 4; для V4P сверить ⚠️):

| Байт | Поле |
|---|---|
| 3 | DeviceType: **85, 91, 105 = Vader 4 Pro** (84=Apex 4, 80/81=Vader 3 Pro, 130=Vader 5 Pro…) |
| 5–8 | MAC (серийник) |
| 9–10 | версия прошивки (LE) |
| 11 | батарея: **уровень 0..5**, 6 = зарядка (НЕ проценты! умножать на 20) |
| 12 | CPU (2 = wch ch573) |
| 13 | подключение: 0 = донгл, 1 = провод |
| 14 | тип motion-сенсора |

### Что можно конфигурировать на устройстве (Space Station surface)

Из `flydigictl/pkg/flydigi/config/beans.go` (Vader 3 Pro, тот же диалект; для V4P сверить ⚠️): ✅

- **KeyMapping** — ремап кнопок: GamePad / Keyboard / Mouse / Burst (turbo) / Virtual /
  Macro / KeyboardBurst / MouseBurst; Turbo, TurboType, Priority; позиции Front/Side/Ext/Fn/Virtual;
  меню-функции (громкость, яркость, play/pause, Xbox Game Bar…).
- **JoyMapping** — per-stick **Curve** (Point0_X/Y, Point1_X/Y, End, Zero≈deadzone, Type).
- **TriggerMapping** — Curve, **AutoTrigger** (режимы, MixedBorder/Params), **TriggerMotor**
  (LineGear/MicrGear: Min/Max/Filter/Vibrlimit/Scale/TimeLimit) — аналог адаптивных триггеров.
- **MotionMapping** — gyro-маппинг на устройстве: Mode, Sensity/X/Y, DeadZero/Zero,
  кнопка активации (OpenKey), SimType.
- **Macro** — списки шагов (Btn, State, TriggerTime / Duration, Interval, UpDuration),
  TriggerType, имя, TotalTime.
- **LED** — режимы: Off / Streamlined / Breathing / Gradient / Feedback / Steady;
  яркость 0–100, скорость 0–100, RGB-группы (16 групп × 10 юнитов).
- **Motor** — MainSwitch, Left/Right: Type, Min, Max, Scale.
- Чтение/запись: `CommandReadConfig(ConfigID)`, `CommandSendConfig(Data, ConfigID)`,
  отдельно LED-конфиг. Профили — несколько слотов (ConfigID).

### Протокол V2 (новое поколение — на будущее) ✅

Apex 5/6, Vader 5 Pro: framing `5A A5`, командный report id `0x03`, входной `0xEF`;
команды: `0x01` info, `0x07` check architecture, `0x10` get status, `0x11` set status,
`0x12` haptic, `0x1C` **acquire controller** (с тегом приложения, напр. "SDL"; heartbeat
30 с; без acquire ввод может не идти). В Space Station есть настройка «Allow third-party
apps to take over mappings». Vader 5 использует **unnumbered reports** (без report id,
все смещения на 1). Для V4P не нужно, но архитектуру стоит заложить расширяемой.

---

## 3. Существующие проекты (что берём)

| Проект | Язык / лицензия | Поддержка V4P | Что полезного |
|---|---|---|---|
| **SDL `SDL_hidapi_flydigi.c`** (libsdl-org/SDL) | C / zlib | ✅ полная (кнопки, gyro, вибро) | Эталонный парсер V1/V2, константы, масштабы, init-последовательность |
| **BANANASJIM/padctl** | Zig / LGPL-2.1 | ✅ TOML-конфиги `vader4-pro.toml` (37d7:3001) и `vader4-pro-04b4-2412.toml` (DInput/2.4G) | Декларативные TOML-описания устройств; uinput/UHID-вывод; слои, gyro-mouse, макросы, FF-passthrough, hotplug, exclusive grab, hot-reload. Архитектурный референс №1. ⚠️ карта кнопок расходится с SDL |
| **pipe01/flydigictl** | Go / GPL-3 | ❌ (Vader 3 Pro; «probably works» для V3/V2/Direwolf2) | Конфигурация устройства (профили, LED, кривые, макросы) через config-блобы; DBus-демон + CLI; libusb; требует DInput/XInput и выгрузки xpad |
| **Jackwmtr/flydigi-apex4-linux** | Python / MIT | ❌ (Apex 4; framing общий с V4P) | **docs/PROTOCOL.md — лучшие измерения «старого диалекта»**; эмуляция DualSense через uhid; методика калибровки сенсоров (`tools/`); SDL-ignore через environment.d; udev-нюансы (правила < 73) |
| **mkaliaha/openflydigi** | Python / MIT (backend) + GPL (GUI) | ❌ (Apex 5/6, Vader 5 exp.) | PROTOCOL.md (CC0), профили 840 байт, макросы, LED, haptics, DualSense-релей (uhid + USB/IP), **safety-модель записи** (read-back, rollback, chunked writes, confirmation gates), Qt/Kirigami GUI |
| **AhmedAmrNabil/DS4Windows-Vader4Pro** | C# / GPL-3 | ✅ (Windows) | Детект всех кнопок incl. M1–M4, C, Z (из релиз-ноутов); референс Windows-подхода (ViGEm) |
| **DuncanTPerkins/vader5-pro-linux-fix** | shell/C / MIT | ❌ (V5P) | Патч SDL для Steam через bwrap; udev-правило отвязки xpad от iface 0; описание numbered vs unnumbered reports |
| **hid-flydigi** (патчи ядра, Denis Benato) | C / GPL-2 | ❌ (только V5P, не в mainline) | Kernel-подход; конфликт xpad; проблема Steam HID-vs-evdev |
| TJLawInOrbit/tux-invader | ? | ❌ (V5P) | gyro aiming, LED, per-game profiles на Linux |
| FilipVajgand/openvader | Swift? / MIT | ❌ (V5P, macOS) | полный конфигуратор V5P — UX-референс |
| AltMugen/Vader5-Control | Python | ❌ (V5P) | конфигуратор + SDL-патчи |
| RafaelDiasCampos/ApexSenseBridge-Linux | ? | ❌ (Apex 4/5/6) | мост в DualSense |
| **input-remapper** (sezanzeb) | Python / GPL-3 | универсальный | evdev→uinput ремап, GUI; архитектурный референс |
| **AntiMicroX** | C++ / GPL-3 | универсальный | gamepad→kbd/mouse, профили, tray |
| **MoltenGamepad** | C++ / GPL-2 | универсальный | uinput-джойстики, слои |
| **SC Controller** | Python / GPL-2 | Steam Controller | gyro-маппинг, radial menu — UX-референс |
| **games-on-whales/inputtino** | C++ + **Rust bindings** (crates.io) | виртуальные устройства | Эмуляция Xbox/PS5/Switch падов с gyro через uinput+uhid; используется в Wolf |
| **flukejones/uhid-virt** | Rust / MIT? | виртуальные HID | UHID-обёртка на Rust |
| **usehid** | Rust | виртуальные HID | кроссплатформенный virtual HID (mouse/kbd/gamepad) |

Ключевой вывод: **протокол V4P уже разобран сообществом** (SDL + padctl + PROTOCOL.md) —
нам не нужно начинать RE с нуля. Нужны: верификация на железе, измерение масштабов IMU,
и полноценный движок маппинга + конфигуратор, которых ни у кого нет в связке.

Сторонние популярные пады (Sony DS4/DualSense, 8BitDo, GameSir, другие Flydigi)
разобраны отдельно: **`docs/DEVICE_SUPPORT_RESEARCH.md`** — какие протоколы открыты,
что уже отдаёт ядро Linux через `hid-playstation`/evdev, VID/PID, объём работ и
что реально проверить без физического устройства.

---

## 4. reWASD — эталон функциональности (v9.5)

Собрано с rewasd.com, help.rewasd.com, обзорных страниц:

**Ремап**
- Геймпад → клавиатура/мышь и обратно (kbd/mouse → virtual gamepad).
- Swap / mute кнопок; кнопки геймпада внутри комбо.
- «Apply to Physical Controller» — вывод прямо на физическое устройство.
- Группировка до 4 устройств в одно; Device Performance (ускорение cycling-макросов).
- Батарея в трее.

**Активаторы (типы нажатий)** ✅ (release 3.1.0 + help)
- Single press, Double press, Triple press, **Long press**, Start press, Release press.
- **Toggle** (тап включает/выключает эмуляцию), **Turbo / Rapid Fire** (повтор при удержании).
- Настраиваемое время нажатия (Press Time) для long/double/triple, шорткатов, слотов.

**Слои и шорткаты**
- **Shift mode**: до 10 дополнительных раскладок (в Basic — 3).
- Шорткаты: маппинг на комбинации 2–4 кнопок.
- **4 слота** конфигов одновременно, переключение хоткеем (2–3 кнопки).

**Комбо / макросы**
- Последовательности клавиш/кнопок/мыши с **паузами, вибрацией, breaks**.

**Аналоговые-controls**
- **Зоны стиков/триггеров**: до 3 маппингов на зону (например, лёгкое/сильное отклонение).
- **Кривые отклика** и **deadzones** для стиков/триггеров.
- Mouse → virtual stick.
- Analog Key Control (аналоговые клавиатуры): actuation points, Rapid Trigger.

**Гироскоп**
- Gyro → mouse / stick (прицеливание).
- **Virtual gyroscope**: эмуляция gyro стиками/триггерами/кнопками (yaw/roll/pitch).

**Виртуальные контроллеры**
- Xbox 360, Xbox One, DS4, DS3, Nintendo Switch Pro.

**Оверлеи и прочее**
- **Radial Menu** (внутриигровое кольцо команд), **Custom Crosshair** (оверлей-прицел).
- **Apps autodetect** — авто-применение конфига per-game/per-app.
- Community configs (библиотека готовых профилей).
- Set the Vibration (настройка/тест вибрации), вибрация в комбо.
- Send Input (внешние скрипты шлют события через маппинг), Mobile Controller (телефон как пад).

**Что НЕ входит в наш MVP** (но учитываем в архитектуре): группировка 4 устройств,
мобильное приложение, консольный бриджинг, аналоговые клавиатуры, ESP32-адаптеры.

---

## 5. Rust-экосистема для проекта

### Работа с устройствами (кроссплатформенно)
- **hidapi-rs** — ✅ ОСНОВНОЙ выбор для HID: работает на Linux/macOS/**Windows**
  (тот же путь, что у SDL). Чтение/запись репортов, энумерация — единый API на всех ОС.
  Альтернатива **nusb** (чистый Rust USB, тоже кроссплатформенный) — если понадобится
  низкоуровневый контроль; **hidreport** — парсер HID-дескрипторов.
- **evdev** (v0.13) — ⚠️ только Linux: энумерация, grab, чтение событий, **uinput
  `VirtualDevice`** (абс. оси, кнопки, FF). Прячем за платформенной абстракцией (PAL).
- **uhid-virt** (flukejones) — ⚠️ только Linux: UHID-устройства, которые подхватывают
  kernel-драйверы (hid-playstation для DS4/DS5, hid-nintendo для Switch Pro).
- **inputtino** (Rust-биндинги к C++) — готовые профили виртуальных Xbox/PS5/Switch
  падов с gyro; в основном Linux-ориентирован — оцениваем при реализации.
- **vigem-client** (Rust-биндинги к ViGEmClient) — ✅ **Windows**: виртуальные
  Xbox 360/Xbox One/DS4 через драйвер **ViGEmBus** (nefarius). Аналог uinput/uhid.
- **HidHide** (nefarius, Windows) — скрытие физического устройства от игр/Steam;
  аналог Linux exclusive grab + SDL ignore-hints.
- **windows** crate — SendInput (виртуальные клавиатура/мышь), GetForegroundWindow
  (per-app профили), WM_DEVICECHANGE (hotplug) на Windows.
- **udev** / libudev-sys — ⚠️ только Linux: hotplug-мониторинг.

### Платформенная абстракция (PAL) — задел под Windows
Ядро (протокол, движок маппинга, профили) — **без ОС-зависимостей**. Всё ОС-специфичное
за trait-ами в крейте `platform`, реализации выбираются через `cfg(target_os)`:

| Возможность | Linux | Windows |
|---|---|---|
| HID чтение/запись | hidapi (hidraw) | hidapi (WinUSB/HID) — **тот же код** |
| Виртуальный геймпад | uinput (evdev) / uhid (DS4/Switch) | ViGEmBus (vigem-client) |
| Виртуальные kbd/mouse | uinput | SendInput (windows crate) |
| Скрытие физ. устройства | exclusive grab + SDL ignore-hints | HidHide |
| Hotplug | udev monitor | WM_DEVICECHANGE / RegisterDeviceNotification |
| IPC UI↔демон | Unix socket | Named pipe |
| Активное приложение | /proc + Wayland portals | GetForegroundWindow + имя процесса |
| Автозапуск | systemd user service | Windows service / Run key / Task Scheduler |
| Оверлеи (radial menu) | layer-shell / X11 | layered window (WS_EX_LAYERED) |
| Пути конфигов | XDG (dirs crate) | %APPDATA% (dirs crate) |

- **interprocess** crate — ✅ кроссплатформенный локальный IPC: Unix domain sockets
  (Linux) + named pipes (Windows) под одним API. Рекомендация: JSON-RPC поверх него.
- **dirs** crate — кроссплатформенные пути конфигов/логов/состояния.
- **tokio** — кроссплатформенный async (или epoll/IOCP для горячего пути 1000 Гц).

### Демон, профили, логирование
- Профили: **serde + toml** (человекочитаемо, как padctl) с JSON-схемой; импорт/экспорт.
- Логирование: **tracing** + **tracing-subscriber** (EnvFilter по модулям/таргетам,
  spans) + **tracing-appender** (ротация файлов). stderr + файл, опционально JSON.
  Уровень `trace` — hex-дампы репортов (feature-gated, выключен по умолчанию ради
  производительности горячего пути). Метрики латентности — отдельные spans/события.
- Linux: udev-правила для hidraw/uinput (uaccess; **номер правил < 73**, иначе
  TAG+="uaccess" не сработает — урок из PROTOCOL.md); systemd user service.
- Windows: установка ViGEmBus/HidHide, сервис/автозапуск — отдельная фаза порта.

### UI-фреймворки (выбор за пользователем; архитектура позволяет отложить)

| Фреймворк | Зрелость (кон. 2026) | Подход | Лицензия | Плюсы для нас | Минусы |
|---|---|---|---|---|---|
| **egui / eframe** | 0.x, очень популярен | immediate mode, свой рендер | MIT/Apache-2 | быстрее всего собрать; идеален для live-визуализации стиков/gyro/кнопок; чистый Rust; маленький бинарь | не «нативный» вид; API churn |
| **iced** | 0.x (experimental по README) | Elm (model-update-view), свой рендер | MIT | чистая типобезопасная архитектура; используется в COSMIC (System76) | кривая обучения Elm; нет live-preview |
| **Slint** | **стабильный 1.x** | декларативный `.slint` DSL, свой рендер | GPLv3 / royalty-free / commercial | polished продуктовый UI; live-preview; стабилен | ещё один мини-язык; лицензия (GPL подходит нашему проекту) |
| **Tauri 2** | **стабильный** | web-frontend в системном webview + Rust core | MIT/Apache-2 | любые web-технологии (React/Svelte), богатые графики; стабильность | webview-зависимость (webkit2gtk), тяжелее; UI на JS/TS |
| **Dioxus** | 0.x | React-like rsx!, webview (GPU-рендер exp.) | MIT/Apache-2 | знаком React-разработчикам; весь Rust | pre-1.0; webview |
| **GPUI** (Zed) | pre-1.0, частые breaking changes | GPU-рендер, builder API | Apache-2? | высочайшая производительность | мало документации; рискованно |
| Floem / Makepad / Xilem / Vizia | молодые | разные | MIT/Apache | интересно | незрелые для продукта |
| GTK4-rs | зрелый | нативные виджеты GNOME | LGPL | нативный вид, зрелость | больше boilerplate; не KDE-стиль |
| cxx-qt | зрелый Qt | Qt/QML + Rust | LGPL/commercial | нативный KDE-вид | сложный билд |

**✅ Выбор пользователя (2026-12-01): iced.** Кроссплатформенный (Linux/Windows/macOS,
рендер wgpu) — подходит под требование будущего порта на Windows. Elm-архитектура
(Model–Message–Update–View) естественно ложится на демон+IPC: `Message` = события IPC,
`Subscription` = стрим состояния устройства, виджет `canvas` = визуализация пада и
редактор кривых. Tray — через крейт `tray-icon`. Риск: iced 0.x, API меняется между
минорами — фиксируем версию в workspace, обновляем осознанно.

### Тестирование (инструменты)
- **cargo test** — unit-тесты: парсер на fixtures, движок на виртуальных часах
  (trait `Clock`), кривые/зоны.
- **proptest** — property-тесты аналоговых преобразований (монотонность кривых,
  границы deadzone, roundtrip нормализации).
- **Интеграционные**: mock `DeviceIo` → движок → loopback виртуального устройства
  (Linux: читаем созданный uinput/uhid через evdev; Windows: ViGEm test sink).
- **Hardware-чек-листы** — выполняются с реальным V4P (см. PLAN.md).
- **CI**: GitHub Actions, матрица **ubuntu-latest + windows-latest** с первого дня —
  кроссплатформенность проверяется continuously, а не в конце.

---

## 6. Риски и открытые вопросы

1. **⚠️ Расхождение карт кнопок SDL vs padctl** — решить тестом на железе (Фаза 0).
2. **⚠️ Масштабы gyro/accel V4P** — измерить (методика apex4-linux `tools/`);
   значения SDL под вопросом.
3. **⚠️ `37d7:3001`** — что за режим (новая прошивка донгла? отдельный endpoint?) —
   проверить lsusb во всех режимах.
4. **⚠️ Bluetooth V4P** — подтвердить отсутствие vendor-интерфейса; если так —
   честно ограничить функциональность в BT-режиме (как apex4-linux).
5. **xpad-конфликт**: в XInput-режиме xpad занимает устройство; нужен либо DInput-режим,
   либо udev-отвязка (как vader5-pro-linux-fix). Не выгружать xpad глобально (сломает
   другие пады) — отвязывать конкретный интерфейс.
6. **Двойной ввод**: SDL/Steam уже читают V4P сами — демон должен скрывать физическое
   устройство (exclusive grab hidraw + `SDL_GAMECONTROLLER_IGNORE_DEVICES` /
   `SDL_JOYSTICK_HIDAPI_FLYDIGI=0` через environment.d, как apex4-linux).
7. **Запись конфигов на устройство** (команды 235/234/231/229/51): точный формат —
   из flydigictl `dinput/`; риск испортить настройки → только после read-back,
   бэкапов и confirmation gates (safety-модель openflydigi).
8. **Античиты**: ремаперы (в т.ч. reWASD) банятся в некоторых онлайн-играх —
   документировать, не обещать обход.
9. **Wayland**: оверлеи (radial menu, crosshair) — через layer-shell (gtk-layer-shell
   или wlr-layer-shell); per-app автопрофили — определение активного окна сложнее
   (DBus portals / compositor-специфично; fallback — по процессам).
10. **Латентность**: 1000 Гц ввод; горячий путь без аллокаций, epoll; цель < 1 мс
    добавленной задержки; измерять по evdev-таймстампам.
11. **Зависимость от прошивки**: поведение может меняться с fw (SDL проверяет
    минимальные версии для V2) — хранить версию в профиле устройства, логировать.

---

## 7. Локальная система (проверено 2026-12-01)

- ОС: CachyOS (Arch-based), Rust **1.98.1** / cargo 1.98.1 установлены.
- Геймпад на момент проверки **не подключён** (в lsusb нет Flydigi) — Фаза 0 начинается
  с подключения и снятия дампов во всех режимах.
- Есть hidraw-устройства (от другой периферии), Bluetooth 5.4 (Realtek).
- Рабочая директория проекта: `/home/monkz/Загрузки/Flydigi Linux (Vader 4 Pro)/`.

---

## 8. Источники

- https://github.com/libsdl-org/SDL — `src/joystick/hidapi/SDL_hidapi_flydigi.c`, `src/joystick/usb_ids.h`
- https://discourse.libsdl.org/t/sdl-add-flydigi-vader-4-pro-hidapi-support-12874/59822
- https://github.com/BANANASJIM/padctl — `devices/flydigi/vader4-pro*.toml`, docs
- https://github.com/pipe01/flydigictl — `pkg/flydigi/{protocol,config}`
- https://github.com/Jackwmtr/flydigi-apex4-linux — `docs/PROTOCOL.md`
- https://github.com/mkaliaha/openflydigi — PROTOCOL.md, docs/
- https://github.com/AhmedAmrNabil/DS4Windows-Vader4Pro
- https://github.com/DuncanTPerkins/vader5-pro-linux-fix
- https://lwn.net/Articles/1093902/ — hid-flydigi v4
- https://patchew.org/linux/20260915171425.11058-1-denis.benato@linux.dev/ — hid-flydigi v5
- https://github.com/ValveSoftware/steam-for-linux/issues/12103
- https://bbs.archlinux.org/viewtopic.php?id=304819
- https://www.rewasd.com/advanced-controller-mapping
- https://www.rewasd.com/releases/release-3.1.0 — activators
- https://help.rewasd.com/basic-functions/activators.html
- https://help.rewasd.com/installation-notes/basic-and-advanced-features.html
- https://jikefan.com/en/app/rewasd/9.5
- https://github.com/games-on-whales/inputtino ; https://crates.io/crates/inputtino
- https://github.com/flukejones/uhid-virt ; https://crates.io/crates/uhid-virt
- https://docs.rs/evdev ; https://crates.io/crates/usehid
- https://www.ruststudio.org/rust-gui-frameworks
- https://github.com/iced-rs/iced — UI-фреймворк (выбран)
- https://github.com/nefarius/ViGEmBus ; https://github.com/nefarius/HidHide — Windows virtual pad / device hiding
- https://crates.io/crates/vigem-client ; https://crates.io/crates/interprocess ; https://crates.io/crates/dirs ; https://crates.io/crates/tracing-appender
- https://github.com/TJLawInOrbit/tux-invader ; https://github.com/FilipVajgand/openvader ; https://github.com/AltMugen/Vader5-Control ; https://github.com/RafaelDiasCampos/ApexSenseBridge-Linux