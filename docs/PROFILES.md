# Профили FlyStation

Профиль — TOML-файл с маппингом, аналоговыми настройками, слоями, комбо и параметрами вибрации. Примеры лежат в `profiles/`: `default.toml`, `fps.toml`, `advanced.toml`.

## Тип геймпада

Поле `device` определяет, к какому подключённому геймпаду профиль можно применить:

- `device = "vader4pro"` — Flydigi Vader 4 Pro в DInput/V1-режиме.
- `device = "xinput"` — универсальный XInput Controller.

Профиль чужого типа остаётся в списке и открывается для просмотра на схеме своего геймпада, но применить его к подключённому железу нельзя. Это ограничение проверяют и UI, и демон.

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

Слои описываются блоками `[[layers]]`. Внутри слоя `layers.map.<КНОПКА>` задаёт действие кнопки, `layers.activators.<КНОПКА>` — активатор (single/double/triple/long/start/release и др.). В примерах встречаются действия `key`, `button`, `mouse_button`, `turbo`, `combo` и `shift`.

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

## Gyro и мышь

Блоки `[gyro]`, `[gyro.flick]`, `[gyro.virtual_gyro]`, `[stick_to_mouse]` и `[mouse_to_stick]` описывают gyro-aim, flick stick, виртуальный gyro и преобразования стик↔мышь. Полный пример — `profiles/advanced.toml`. В XInput-режиме gyro и LED недоступны аппаратно, поэтому соответствующие настройки не применяются к XInput-профилям.

## Проверка профиля

Перед применением профиль проходит валидацию движка: тип устройства, лимиты комбо, `rumble_level`, коды клавиш/кнопок мыши и структура слоёв. Если профиль слишком большой для IPC-лимита, клиент отклоняет запрос до отправки с понятной ошибкой; в этом случае уменьшите число шагов макросов или разделите профиль.
