# Профили FlyStation

Профиль — TOML-файл с маппингом, аналоговыми настройками, слоями, комбо и параметрами вибрации. Примеры лежат в `profiles/`: `default.toml`, `fps.toml`, `advanced.toml`.

## Тип геймпада

Поле `device` определяет, к какому подключённому геймпаду профиль можно применить:

- `device = "vader4pro"` — Flydigi Vader 4 Pro в DInput/V1-режиме.
- `device = "xinput"` — универсальный XInput Controller.
- `device = "switch-pro"` — Nintendo Switch Pro Controller (057e:2009, USB/Bluetooth HID).

Профиль чужого типа остаётся в списке и открывается для просмотра на схеме своего геймпада, но применить его к подключённому железу нельзя. Это ограничение проверяют и UI, и демон.

У Switch Pro Controller есть кнопка Capture и IMU (гироскоп и акселерометр), но нет M1–M4, C/Z и аналоговых триггеров: ZL/ZR цифровые, поэтому lt/rt принимают только 0 или 255. Конфиг Flydigi и LED-подсветка недоступны; демон включает светодиод игрока P1 и HD-вибрацию двух актуаторов.

## Базовая структура

```toml
name = "default"
device = "vader4pro"
rumble_level = 100

[analog.left_stick]
deadzone = 0.08

[[layers]]
name = "base"

[layers.map.M1]
type = "key"
code = "KEY_LEFTSHIFT"
```

`rumble_level` — общий уровень вибрации профиля от 0 до 100%. По умолчанию 100. Он масштабирует игровую FF-вибрацию и вибрацию комбо после применения профиля; тест в панели «Виброотклик» применяет уровень черновика сразу.

## Слои и действия

Слои описываются блоками `[[layers]]`. Внутри слоя `layers.map.<КНОПКА>` задаёт действие кнопки, `layers.activators.<КНОПКА>` — активатор (single/double/triple/long/start/release и др.). В примерах встречаются действия `key`, `button`, `mouse_button`, `turbo`, `combo`, `shift` и `radial`.

Shift-действие удерживает целевой слой, пока кнопка нажата. Слоты переключаются через `[[slot_hotkeys]]`, а комбинации кнопок — через `[[shortcuts]]`.

## Аналоговые настройки и зоны

Для стиков и триггеров задаются `deadzone`, кривые и зоны. Зона стика или триггера срабатывает в диапазоне `min..max` и может включать маппинги вида `key:KEY_W`, `button:B`, `mouse:BTN_LEFT`.

Пример зон и кривых — `profiles/advanced.toml` и `profiles/fps.toml`.

## Комбо и макросы

Комбо описывается блоком `[[combos]]` и шагами `[[combos.steps]]`:

```toml
[[combos]]
name = "ult"
repeat = 1

[[combos.steps]]
type = "press_key"
code = "KEY_R"

[[combos.steps]]
type = "pause"
ms = 80

[[combos.steps]]
type = "release_key"
code = "KEY_R"
```

Единые лимиты валидации: `repeat` — 0..=1000, пауза — до 60000 мс. `repeat = 1` означает один проход, `repeat = 0` — повторять до остановки комбо. Слайдеры в UI уже уже, ручной ввод ограничен теми же максимумами валидации.

Типы шагов: `press_button`, `release_button`, `press_key`, `release_key`, `press_mouse`, `release_mouse`, `stick`, `trigger`, `pause`, `rumble`.

## Radial-меню

Radial-меню описываются блоками `[[radial_menus]]`, в каждом — от 2 до 8 секторов. Сектор 0 — вверх, остальные идут по часовой стрелке. Цель сектора задаётся строкой `key:<код>`, `button:<кнопка>`, `mouse:<кнопка>` или `combo:<имя макроса>`:

```toml
[[radial_menus]]
name = "quick"

[[radial_menus.sectors]]
label = "Вверх"
target = "key:KEY_1"

[[radial_menus.sectors]]
label = "Вправо"
target = "key:KEY_2"

[[radial_menus.sectors]]
label = "Вниз"
target = "key:KEY_3"

[[radial_menus.sectors]]
label = "Влево"
target = "key:KEY_4"
```

Меню назначается кнопке действием `radial`:

```toml
[layers.map.M1]
type = "radial"
menu = "quick"
```

Меню открыто, пока кнопка-источник зажата. Сектор выбирается правым стиком (мёртвая зона 0.5), при отпускании кнопки действие сектора срабатывает импульсом 80 мс, а цель `combo:` запускает макрос. Открытое меню и выбранный сектор показываются колесом в окне FlyStation. Редактор меню — панель «Radial» в разделе маппинга.

## Gyro и мышь

Блоки `[gyro]`, `[gyro.flick]`, `[gyro.virtual_gyro]`, `[stick_to_mouse]` и `[mouse_to_stick]` описывают gyro-aim, flick stick, виртуальный gyro и преобразования стик↔мышь. Полный пример — `profiles/advanced.toml`. В XInput-режиме gyro и LED недоступны аппаратно, поэтому соответствующие настройки не применяются к XInput-профилям. У Switch Pro gyro доступен через IMU стандартного репорта 0x30 и работает с теми же настройками `[gyro]`; LED-конфига Flydigi у него нет. В `[gyro]` поля `invert_x` и `invert_y` инвертируют горизонтальный и вертикальный каналы gyro-aim, а `invert_z` инвертирует крен (roll, третью ось) в выходном gyro.

## Проверка профиля

Перед применением профиль проходит валидацию движка: тип устройства, лимиты комбо, `rumble_level`, коды клавиш/кнопок мыши и структура слоёв. Если профиль слишком большой для IPC-лимита, клиент отклоняет запрос до отправки с понятной ошибкой; в этом случае уменьшите число шагов макросов или разделите профиль.
