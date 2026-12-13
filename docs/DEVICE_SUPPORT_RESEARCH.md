# Поддержка сторонних геймпадов: исследование

Дата: 2026-12-11. Статус: **только исследование**, код не менялся.

Цель — понять, какие популярные геймпады можно добавить в FlyStation,
какие у них открытые протоколы/референсные реализации и насколько реально
сделать поддержку без физического устройства на руках.

---

## 1. Краткий вывод

1. **На Linux большая часть работы уже сделана ядром.** Для Sony DualShock 4 /
   DualSense, Xbox, 8BitDo и GameSir в стандартных режимах ядро создаёт обычные
   evdev-устройства. Для базового ремапа (кнопки, стики, триггеры, вибрация)
   достаточно читать evdev, а не разбирать HID-репорты производителя.
2. **Самый выгодный первый шаг — не «драйвер DualSense», а общий evdev-backend**
   с нормализацией осей и конфигурацией под конкретный тип пада. Один такой
   backend закрывает сразу Sony, Xbox, 8BitDo и GameSir в стандартных режимах.
3. **Sony — самый простой и популярный кандидат.** Канонический драйвер
   `hid-playstation` в ядре Linux написан при участии Sony, открыт (GPL-2.0+)
   и сам разбирает USB/Bluetooth-репорты, калибровки, тачпад, гироскоп,
   светодиод и батарею. Нам остаётся evdev-адаптер.
4. **Flydigi V1 (Apex 4, Vader 3 Pro) — второй по выгоде.** Тот же VID/PID
   `04b4:2412`, тот же 32-байтовый входной репорт и команда `0xEC`, что у
   Vader 4 Pro. Текущий парсер, скорее всего, уже читает их ввод; не хватает
   определения модели, per-model возможностей и подписей в UI.
5. **8BitDo и GameSir в XInput-режиме, вероятно, уже работают** через текущий
   XInput-backend (`045e:028e`), но без дополнительных кнопок и с подписью
   «XInput Controller». Это вопрос автоопределения и документации, а не нового
   протокола.
6. **Без железа можно написать и синтетически протестировать 70–80% кода,**
   но статус «поддержано» нельзя ставить без хотя бы одного живого тестера.
   Особенно это касается Flydigi V1/V2 и vendor-режимов 8BitDo/GameSir.

---

## 2. Что уже есть в проекте

| Компонент | Сейчас |
|---|---|
| Вход Flydigi V1 | `flydigi-proto::v1`, vendor HID `04b4:2412`, interface `0xFFA0` |
| Вход XInput | `flydigi-proto::xinput` + `platform::linux::XInputPad`, только `045e:028e` |
| Вход Switch Pro | `flydigi-proto::switch` + hidraw-сессия, `057e:2009` |
| Модель состояния | `DeviceState` + `Buttons` (A/B/X/Y, M1–M4, C/Z, LT/RT, gyro) |
| Профили | `device = "vader4pro" / "xinput" / "switch-pro"` |
| Выход | виртуальный Xbox 360 pad (uinput) или Switch Pro (uhid), `native` |
| UI | подписи кнопок зависят от `device_kind` |

Ограничения, важные для расширения:

- `find_xinput_path()` жёстко проверяет `045e:028e`, поэтому DualSense,
  DualShock 4 и Xbox One/Series туда не попадают.
- `XInputState` рассчитан на диапазоны xpad Vader 4 Pro: стики
  `-32768..32767`, триггеры `0..255`. У Sony стики и триггеры приходят
  как `0..255` (центр 128), поэтому нужна нормализация по `AbsInfo`.
- В `XInputState` face-кнопки намеренно переставлены: на Vader 4 Pro в
  XInput физическая X даёт `BTN_NORTH`, физическая Y — `BTN_WEST`. Для
  стандартного evdev (Sony, 8BitDo) соответствие обычное:
  `BTN_WEST = X`, `BTN_NORTH = Y`. Переиспользовать XInput-маппинг нельзя.
- `device_kind` — плоская строка; новые модели потребуют новых значений
  и веток в профилях/UI.

---

## 3. Насколько протоколы «открытые»

| Семейство | Статус | Что можно использовать |
|---|---|---|
| **Sony DS4 / DualSense** | Официальной PDF-спеки нет, но есть канонический открытый драйвер ядра от Sony (`hid-playstation`, GPL-2.0+, в mainline с Linux 5.12) и открытые реализации SDL (zlib) | `hid-playstation.c`, `SDL_hidapi_ps4.c`, `SDL_hidapi_ps5.c` |
| **Flydigi V1** | Реверс-инжиниринг сообщества; протокол документирован | `openflydigi` (CC0), `flydigictl` (GPL-3), `flydigi-apex4-linux` (MIT), SDL `SDL_hidapi_flydigi.c` |
| **Flydigi V2** | То же, новое поколение; есть acquire/heartbeat и unnumbered reports | `openflydigi`, SDL `SDL_hidapi_flydigi.c` |
| **8BitDo** | Официального протокола нет; XInput/Switch режимы — стандартные, vendor-режим разобран в SDL | `SDL_hidapi_8bitdo.c` (zlib), `SDL_joystick.c` |
| **GameSir** | Официального протокола нет; старые модели обычно XInput, 8K-модели разобраны в SDL | `SDL_hidapi_gamesir.c` (zlib) |
| **Xbox** | XInput/XUSB — публичный стандарт; Linux `xpad` | `xpad`, `hid-ids.h` |
| **Switch Pro** | Уже поддержан; протокол документирован сообществом | `dekuNukem/Nintendo_Switch_Reverse_Engineering` |

Практический вывод: «открытость» у Sony и Flydigi достаточная, чтобы писать
код; у 8BitDo/GameSir открыта не спека, а реализация в SDL. Для базовых
режимов этого хватает, для vendor-фич — нет.

---

## 4. Кандидаты

### 4.1 Sony

| Модель | VID:PID | Как ядро отдаёт ввод | Что нужно добавить | Сложность |
|---|---|---|---|---|
| DualSense | `054c:0ce6` | `hid-playstation` → evdev gamepad + Motion Sensors + Touchpad; FF_RUMBLE, LED, battery | evdev-адаптер Sony, нормализация 0..255, профиль `dualsense`, подписи Cross/Circle/Square/Triangle, вибрация; gyro/тачпад/LED — вторым этапом | низкая-средняя |
| DualSense Edge | `054c:0df2` | то же + `BTN_TRIGGER_HAPPY1..4` для лепестков | то же + маппинг лепестков на M1–M4 | низкая-средняя |
| DualShock 4 | `054c:05c4`, `054c:09cc`, dongle `054c:0ba0` | `hid-playstation` → evdev; FF_RUMBLE, lightbar | тот же backend, профиль `dualshock4`, подписи | низкая |
| DualShock 3 | `054c:0268` | `hid-sony` → evdev | старый стандарт; низкий приоритет | низкая, но модель устарела |

Ключевой момент: **адаптивные триггеры DualSense в mainline `hid-playstation`
не экспортируются**. Для них нужен отдельный raw-HID output/feature-протокол.
Но для ремапа они и не нужны: игры всё равно видят наш виртуальный Xbox-пад.
Светодиод и батарея доступны через sysfs (LED class / power_supply), вибрация —
через FF на evdev.

### 4.2 Flydigi

| Модель | VID:PID | Device type (0xEC) | Что нужно | Сложность |
|---|---|---|---|---|
| Apex 4 | `04b4:2412` | 84 | определение модели, per-model кнопки/масштабы gyro, подписи | низкая-средняя |
| Vader 3 Pro | `04b4:2412` | 80/81 | то же; конфиг-код проекта уже писался по Vader 3 Pro | низкая |
| Vader 2 / 2 Pro | `04b4:2412` | 20/21/23, 22 | то же, но старые | низкая |
| Apex 3 | `04b4:2412` | 24/26/29 | то же | низкая-средняя |
| Apex 2 | `04b4:2412` | 19 | то же | низкая |
| Direwolf 3/4 | вероятно `04b4:2412` | не выделен в SDL | требует проверки; вероятно V1 framing | средняя |
| Apex 5 | `37d7:2501` | 128/129/133/134 | V2: новый framing, acquire/heartbeat, unnumbered reports | высокая |
| Apex 6 / 6 Pro | `37d7:2502` | 149/150/152 | V2 | высокая |
| Vader 5 Pro | `37d7:2401` | 130 | V2; SDL использует unnumbered reports | высокая |

Для V1 уже есть общий протокол: report id `0x04` (input), `0x05` (command),
`0xEC` (device info), 32-байтовый входной репорт. Текущий парсер Vader 4 Pro
совпадает с SDL. Поэтому Apex 4 и Vader 3 Pro — это в первую очередь
**метаданные модели**, а не новый драйвер.

Для V2 нужен отдельный протокольный модуль: framing `5A A5`, команды
acquire/heartbeat, minimum firmware, другие карты кнопок и масштабы.
Это уже полноценная новая поддержка, а не «добавить PID».

### 4.3 8BitDo

| Модель | Режимы и VID:PID | Что это значит | Сложность |
|---|---|---|---|
| Pro 2 | XInput `045e:028e`; DInput `2dc8:6003/6006`; Switch часто `057e:2009` | В XInput/Switch текущие backend'ы, вероятно, уже видят пад; DInput — vendor-репорты | XInput — низкая; DInput — средняя |
| Ultimate 2C | XInput `045e:028e`; DInput `2dc8:301b/301c/301d` | То же; 2C без гироскопа/вибрации в DInput по SDL | низкая/средняя |
| Ultimate 3 | DInput `2dc8:202f` (+ XInput/Switch режимы) | SDL поддерживает enhanced report, гироскоп, вибрацию | средняя |
| Pro 3 | DInput `2dc8:6009` | Аналогично Pro 2 | средняя |
| SN30 Pro / SF30 Pro | `2dc8:6000/6001/6100/6101` | Старые, но протокол в SDL есть | средняя |

8BitDo в XInput-режиме — это обычный Xbox 360 pad, поэтому текущий
`XInputPad` должен работать. Основные пробелы: автоматическое определение
модели, подписи в UI и дополнительные кнопки (L4/R4, paddles), которых
в XInput-режиме нет.

### 4.4 GameSir

| Модель | VID:PID | Что нужно | Сложность |
|---|---|---|---|
| G7 Pro 8K | `3537:10b8` (8K/vendor), в XInput обычно `045e:028e` | XInput уже работает; vendor 8K — 64-байтовые репорты, гироскоп, LED, доп. кнопки | XInput — низкая; vendor — средняя-высокая |
| Tarantula 8K | `3537:103c` | То же; SDL требует firmware > 553 | средняя-высокая |
| T4 Kaleid / Cyclone и др. | обычно `045e:028e` в XInput | Скорее всего уже работает как Xbox-пад | низкая |

GameSir — самый «нишевый» из списка: популярность высокая в киберспорте,
но открытого протокола нет, а vendor-режим документирован только в SDL и
только для двух 8K-моделей.

### 4.5 Xbox (бонус)

| Модель | VID:PID | Что нужно | Сложность |
|---|---|---|---|
| Xbox One / Series | `045e:0b12`, `0b13`, `0b20` и др. | Расширить `find_xinput_path` или перейти на generic evdev | низкая |

Xbox-контроллеры — самые популярные на PC. Если делать generic evdev-backend,
они закрываются почти бесплатно. Это логичный побочный эффект, даже если
пользователь просил не их.

---

## 5. Рекомендованный порядок

### Шаг 1. Generic evdev backend + Sony DualShock 4 / DualSense

Почему первым:

- Один код на два самых популярных «не-Xbox» пада.
- Ядро уже разбирает USB/Bluetooth, CRC, калибровки, тачпад, гироскоп.
- Можно тестировать без железа через uinput: создать виртуальный evdev-пад
  с VID/PID `054c:0ce6` и теми же capabilities, подать события, проверить
  весь путь до виртуального Xbox-пада.
- Закрывает основу для Xbox One/Series и стандартных 8BitDo/GameSir.

Объём: ~5–8 дней на ввод/вибрацию/профили/UI; +2–3 дня на гироскоп;
+2 дня на LED/батарею. Риск низкий-средний.

### Шаг 2. Flydigi V1: Apex 4 + Vader 3 Pro

Почему:

- Тот же `04b4:2412`, тот же framing, текущий парсер уже почти подходит.
- Apex 4 и Vader 3 Pro — самые популярные старые Flydigi.
- Добавление — это определение `device_type`, per-model capabilities,
  подписи кнопок и осторожная работа с конфиг-блобом.

Объём: ~2–4 дня на модель, если ввод действительно совпадает.
Риск средний: без железа нельзя подтвердить карту дополнительных кнопок
и масштабы gyro.

### Шаг 3. 8BitDo / GameSir в стандартных режимах

Почему:

- В XInput-режиме они уже прикидываются `045e:028e`; текущий backend
  должен работать.
- Нужно: автоопределение по имени/VID/PID, корректная подпись в UI,
  документация «в каком режиме подключать», список ограничений.
- DInput/vendor-режимы — отдельно и только при наличии тестеров.

Объём: ~1–2 дня на автоопределение и документацию; DInput — 4–6 дней;
GameSir 8K vendor — 5–8 дней.

### Шаг 4. Flydigi V2 (Apex 5/6, Vader 5 Pro)

Почему позже:

- Новый протокол, acquire/heartbeat, unnumbered reports, другие карты.
- Без железа высокий риск неверных команд и, что хуже, неудачных записей
  конфига в устройство.
- SDL и openflydigi дают хорошую базу, но это уже полноценная новая
  поддержка, а не расширение V1.

Объём: ~8–12 дней. Риск высокий.

### 5.1 Что конкретно менять в коде

| Место | Изменение |
|---|---|
| `crates/flydigi-proto/src/discovery.rs` | Классификация устройств: Sony, generic evdev, 8BitDo/GameSir в стандартных режимах; не считать любой `04b4:2412` «Vader 4 Pro» |
| `crates/platform/src/linux.rs` | `GenericEvdevPad` (нормализация `AbsInfo`, FF_RUMBLE), `SonyPad` (gamepad + Motion Sensors + Touchpad), выбор узлов по capabilities/имени, исключение своего виртуального пада `0xfeed:0x0001` |
| `crates/flystationd/src/main.rs` | Обобщить `run_xinput_session_inner` в evdev-сессию; новые `device_kind`; горячее подключение нескольких узлов |
| `crates/input-engine/src/profile.rs` | Новые `device`: `dualsense`, `dualshock4`, `generic`; маппинг `connected_kind_of`, `default_device_for_connected_kind`, `device_label` |
| `crates/flystation-ui/src/pages/layout.rs` | Подписи кнопок для Sony (Cross/Circle/Square/Triangle) и generic-падов; capability-driven скрытие недоступных кнопок |
| `crates/flydigi-proto/src/v1.rs` | Per-model `device_type` → модель, кнопки, масштабы gyro/accel; не менять общий 32-байтовый парсер без тестов |
| `crates/flystation-ui/src/pages/analog.rs` | Схема пада для новых моделей (какие стики/триггеры/кнопки реально есть) |
| тесты | uinput-replay для evdev, synthetic-репорты для HID, проверки профилей/UI-подписей |

### 5.2 Оценка трудозатрат

Оценка для одного разработчика, без времени на ожидание тестеров:

| Работа | Дни | Что нужно для статуса «verified» |
|---|---:|---|
| Generic evdev: ввод, нормализация, вибрация, профили, UI | 5–8 | DS4 или DualSense |
| Sony: гироскоп + акселерометр | 2–3 | DS4 или DualSense |
| Sony: LED и батарея через sysfs | 1–2 | DS4 или DualSense |
| Flydigi V1: определение модели и метаданные (Apex 4, V3P) | 2–4 | Apex 4 / Vader 3 Pro |
| 8BitDo/GameSir XInput: автоопределение и документация | 1–2 | любой из списка |
| 8BitDo DInput: парсер и доп. кнопки | 4–6 | Pro 2 / Ultimate 2C |
| GameSir 8K vendor | 5–8 | G7 Pro 8K / Tarantula 8K |
| Flydigi V2: полноценный backend | 8–12 | Apex 5/6 или Vader 5 Pro |

Это оптимистичные оценки: они предполагают, что протокол и evdev-путь
совпадают с референсом. Реальная проверка на железе почти всегда добавляет
1–3 дня на квирки прошивки.

---

## 6. Сложность без физического устройства

| Семейство | Что можно сделать без железа | Что нельзя проверить | Итоговая уверенность |
|---|---|---|---|
| Sony DS4 / DualSense | evdev-адаптер, нормализация, профили, UI, uinput-тесты | BT-подключение, калибровки, поведение тачпада/гироскопа, LED | 70–80% |
| Flydigi V1 (Apex 4, V3P) | определение device_type, парсер, synthetic-репорты | карты доп. кнопок, масштабы gyro, конфиг-блоб | 60–70% |
| 8BitDo / GameSir XInput | ничего или почти ничего: текущий backend | только реальная проверка, что пад определяется | 85–90% |
| 8BitDo DInput | парсер по SDL, synthetic-репорты | режимы переключения, прошивки, доп. кнопки | 50–60% |
| GameSir vendor 8K | парсер по SDL | прошивка, 8K-режим, гироскоп, LED | 40–50% |
| Flydigi V2 | протокол по openflydigi/SDL | acquire/heartbeat, firmware, запись конфига | 40–50% |

Практическое правило: **код можно писать, статус «поддержано» — нельзя**.
Нужны три уровня в документации/UI:

1. `experimental` — код есть, проверен только синтетикой;
2. `community-tested` — есть отчёт хотя бы одного владельца;
3. `verified` — проверено на живой модели (USB/BT, кнопки, вибрация).

---

## 7. Как тестировать без железа

1. **Synthetic-репорты.** Для HID-протоколов — фикстуры пакетов из SDL,
   openflydigi, flydigictl. Для evdev — последовательности `(type, code, value)`.
   Юнит-тесты парсеров и нормализации.
2. **uinput-replay.** Создать виртуальный evdev-пад с нужными VID/PID и
   capabilities, подать записанный поток событий и проверить, что демон
   выдаёт ожидаемые нажатия/оси на виртуальном паде. Это уже используется
   в проекте для виртуальных устройств.
3. **Записанные трейсы.** Добавить `tests/fixtures/<model>/*.events` или
   `*.bin` и гонять их в CI. Для парсеров — proptest/фаззинг на коротких
   и битых пакетах.
4. **Диагностика для тестеров.** Добавить `flystation-cli devices --dump`
   (VID/PID, имя, HID-дескриптор, evdev capabilities, 5–10 сырых репортов)
   и `--capture` для записи сессии. Это резко упрощает удалённую проверку.
5. **Матрица совместимости.** Один тестер на модель; отчёт: USB/BT, режим,
   прошивка, что работает, что нет. Без этого не повышать статус.

Чего синтетика не заменит: привязку kernel-драйвера, поведение прошивки,
BT-спаривание/переподключение, калибровочные данные, grab, тайминги
LED/вибрации, горячее подключение.

---

## 8. Технические заметки: Sony evdev

Для `hid-playstation` на типичном DualSense/DualShock 4 создаются три
evdev-узла:

- gamepad: кнопки, стики, триггеры, FF_RUMBLE;
- `... Motion Sensors`: гироскоп (`ABS_RX/RY/RZ`) и акселерометр (`ABS_X/Y/Z`);
- `... Touchpad`: мультитач и клик `BTN_LEFT`.

Маппинг gamepad (стандартный evdev, не xpad-квирк):

| evdev | Смысл |
|---|---|
| `BTN_SOUTH` | Cross / A |
| `BTN_EAST` | Circle / B |
| `BTN_WEST` | Square / X |
| `BTN_NORTH` | Triangle / Y |
| `BTN_TL` / `BTN_TR` | L1 / R1 |
| `BTN_TL2` / `BTN_TR2` | L2 / R2 (цифровые) |
| `BTN_SELECT` | Create / Share |
| `BTN_START` | Options |
| `BTN_MODE` | PS |
| `BTN_THUMBL` / `BTN_THUMBR` | L3 / R3 |
| `ABS_X/Y`, `ABS_RX/RY` | стики, **0..255, центр 128** |
| `ABS_Z/RZ` | триггеры, **0..255** |
| `ABS_HAT0X/Y` | крестовина, -1..1 |
| `BTN_TRIGGER_HAPPY1..4` | лепестки DualSense Edge |

Важно: не переиспользовать `XInputState` как есть. Там стики уже
`-32768..32767`, а face-кнопки переставлены под квирк xpad Vader 4 Pro.
Для Sony нужен отдельный маппинг + нормализация через `AbsInfo`.

Гироскоп: `hid-playstation` отдаёт калиброванные значения в единицах
1/1024 °/с, акселерометр — 1/8192 g. Для `DeviceState.gyro` нужно делить
на 1024 (и при необходимости менять знаки/порядок осей — проверить на живом
устройстве). Тачпад для ремапа можно свести к клику `BTN_LEFT`; полноценные
координаты — отдельная задача.

Вибрация: FF_RUMBLE на gamepad evdev, текущий код `XInputPad` почти
переиспользуется. LED: class LED `...:rgb:indicator` в sysfs. Батарея:
`/sys/class/power_supply/ps-controller-battery-*`.

Ограничение: адаптивные триггеры DualSense в mainline не экспортируются.
Для них нужен raw-HID output; для базового ремапа не требуется.

---

## 9. Технические заметки: Flydigi V1

Общий протокол для Apex 2/3/4, Vader 2/2 Pro/3/3 Pro/4 Pro:

- VID/PID `04b4:2412`, vendor interface usage page `0xFFA0`;
- input report `0x04`, command report `0x05`, device info `0xEC`;
- 32-байтовый входной репорт, карта кнопок совпадает с SDL;
- device type в ответе `0xEC`: 19 Apex 2; 24/26/29 Apex 3; 84 Apex 4;
  20/21/23 Vader 2; 22 Vader 2 Pro; 28 Vader 3; 80/81 Vader 3 Pro;
  85/91/105 Vader 4 Pro.

Что уже вероятно работает: чтение кнопок/стиков/триггеров, команда device info.
Что нужно: определить модель по `device_type`, включить/выключить
дополнительные кнопки (C/Z, L/M/RM), выбрать масштабы gyro, обновить
подписи в UI и не сломать конфиг-блоб.

Масштабы сенсоров по SDL (ориентир, требует проверки на живой модели):

| Модели | Accel | Gyro (полная шкала) |
|---|---|---|
| Vader 3 Pro, Vader 4 Pro | `1/256 g` на LSB | ±72000 / ±72000 / ±1200 °/с |
| Apex 4 | `1/800 g` на LSB | ±12750 / ±12750 / ±3500 °/с |
| Apex 5/6, Vader 5 Pro | `1/4096 g` на LSB | ±2000 °/с по всем осям |

Текущий `v1.rs` жёстко использует масштабы Vader 4 Pro (`72000/1200`,
`1/256`). Для Apex 4/Vader 3 Pro их нужно вынести в per-model конфиг,
иначе gyro→mouse будет врать в разы.

Конфиг-блоб: у Vader 3 Pro версия 0.2, у Vader 4 Pro — 1.3; проект уже
поддерживает оба major. Для Apex 4 запись конфига нужно делать только
после read-back и с осторожностью — без железа это не проверить.

Дополнение по живому Vader 2 (DeviceType 20, 2026-12-13):

- **Gyro**: поля V4P-карты (accel 11–16, gyro 26/18/29) у V2 мертвы
  (нули/константы во всех режимах). Живые оси — две 12-битные знаковые
  в байтах 4–6: yaw = `byte4 | (byte5&0xF)<<8`, pitch =
  `(byte5>>4) | byte6<<4` (та же упаковка, что 12-битная копия yaw
  у Apex 4). Активны и в обычном режиме, и в gyro-mouse; направленная
  проверка корреляцией с REL_X/REL_Y собственной мыши пада дала 1.00
  по обеим осям. Accel и roll отсутствуют. Масштаб принят оценкой
  2.0 °/с за LSB (калибровка не проводилась).
- **Конфиг поколения V1 (версия 0.1)**: имя профиля 12 байт GBK
  («我的默认配置»), затем Basic LED (10 байт, как в V2), KeyMapping
  32×1 байт, JoyMapping 2×5 байт, резерв 66..76, Motion 7 байт,
  motor level, lunpan, макросы. Раскладка — декомпилированный
  Space Station 1.0.5.6 (`ApexSpace.ConfigUtils`) + живой дамп;
  flydigictl этот формат отвергает («can't parse config V1»),
  отдельного LED-блоба (229) у V2 нет — подсветка в Basic LED.
- **Чтение конфига по донглу 2.4G на V2 теряет ~15% пакетов в каждой
  передаче 235** (отдельные пакеты — редко): последовательный приём
  flydigictl там не собирается никогда. Наш ридер принимает пакеты
  в любом порядке и дособирает блоб с повторных передач; ретраи
  засчитываются только без прогресса (свой счётчик в `DeviceOpRunner`).

---

## 10. Технические заметки: 8BitDo и GameSir

8BitDo:

- XInput-режим: `045e:028e`, обычный Xbox 360 pad. Текущий backend должен
  работать, включая вибрацию.
- Switch-режим: часто `057e:2009`; текущий Switch-backend может увидеть пад,
  но совместимость с конкретной прошивкой не гарантирована.
- DInput/vendor: `2dc8:xxxx`, отчёты 0x04/0x30, гироскоп и доп. кнопки.
  Референс — `SDL_hidapi_8bitdo.c`. Официальной спеки нет.
- Не переключать режим автоматически: это делает пользователь кнопками
  на паде. Мы можем только определить текущий режим по VID/PID.

GameSir:

- XInput-режим: обычно `045e:028e`, текущий backend.
- 8K/vendor: `3537:10b8` (G7 Pro 8K), `3537:103c` (Tarantula 8K).
  SDL использует 64-байтовые репорты, header `A1 C8`, гироскоп, LED,
  доп. кнопки L4–L8/R4–R8. Для Tarantula нужна прошивка > 553.
- Официальной спеки нет; всё, что есть — SDL-драйвер. Без железа
  рискованно, особенно LED/вибрация.

---

## 11. Риски

1. **Клоны и варианты PID.** Один и тот же продукт может иметь разные
   VID/PID в USB/BT/донгле и разные прошивки. Нельзя строить поддержку
   только на одном PID.
2. **Несколько evdev-узлов.** У Sony их три; легко открыть не тот узел
   или захватить тачпад вместо геймпада. Нужен выбор по capabilities и имени.
3. **Свой виртуальный пад.** При generic-детекте нужно исключать
   `0xfeed:0x0001` и другие собственные устройства, иначе демон захватит
   сам себя.
4. **Grab и Steam.** evdev grab скрывает пад от игр, но конфликтует с
   Steam Input/SDL. Нужны ignore-hints/udev, как уже сделано для V1/Switch.
5. **Нормализация осей.** Разные диапазоны (`0..255`, `-32768..32767`,
   `0..65535`) и центры. Ошибка даёт дрейф стика или мёртвые зоны.
6. **Ожидания пользователей.** «Поддержка DualSense» часто означает
   адаптивные триггеры и гироскоп в Steam. Базовый ремап через виртуальный
   Xbox-пад этого не даёт; нужно явно писать, что поддерживается.
7. **Совместимость лицензий.** С 2026-12-13 (этап D) проект под MIT
   (ранее GPL-3.0+): `hid-playstation` — GPL-2.0-or-later, SDL — zlib,
   openflydigi — CC0. Прямое копирование GPL-2.0-only кода в MIT-проект
   недопустимо; лучше реализовывать по документации.
8. **Безопасность записи конфига.** Для Flydigi V2 и новых моделей
   обязательно read-back/rollback, как в текущей safety-модели.

---

## 12. Итоговая рекомендация

Добавлять в таком порядке:

1. **Sony DualSense** (`054c:0ce6`) — самый популярный современный пад,
   минимальный объём кода благодаря `hid-playstation`.
2. **Sony DualShock 4** (`054c:05c4/09cc`) — почти бесплатно после DualSense,
   огромная установленная база.
3. **Flydigi Apex 4** (`04b4:2412`, device type 84) — тот же V1-протокол,
   популярная модель, мало кода.
4. **Flydigi Vader 3 Pro** (`04b4:2412`, device type 80/81) — то же,
   и конфиг-код проекта уже писался по этой модели.
5. **8BitDo Pro 2 / Ultimate 2C в XInput-режиме** — вероятно, уже работает;
   нужны автоопределение, подписи и документация. DInput — позже.
6. **GameSir G7 Pro в XInput-режиме** — аналогично; vendor 8K — только
   при наличии тестера.

Не начинать с Flydigi V2 и GameSir 8K vendor: это самые дорогие и рискованные
направления, и без живого устройства они дадут больше неизвестных, чем пользы.

---

## 13. Источники

- Linux `hid-playstation` (Sony, GPL-2.0+):
  <https://github.com/torvalds/linux/blob/master/drivers/hid/hid-playstation.c>
- Linux HID IDs (Sony PID):
  <https://github.com/torvalds/linux/blob/master/drivers/hid/hid-ids.h>
- SDL PS4 driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_ps4.c>
- SDL PS5 driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_ps5.c>
- SDL 8BitDo driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_8bitdo.c>
- SDL GameSir driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_gamesir.c>
- SDL Flydigi driver:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_flydigi.c>
- SDL USB IDs:
  <https://github.com/libsdl-org/SDL/blob/main/src/joystick/usb_ids.h>
- openflydigi (протокол V2, CC0):
  <https://github.com/mkaliaha/openflydigi>
- flydigictl (V1/V2, GPL-3):
  <https://github.com/pipe01/flydigictl>
- flydigi-apex4-linux (протокол Apex 4, MIT):
  <https://github.com/Jackwmtr/flydigi-apex4-linux>
- Nintendo Switch Reverse Engineering:
  <https://github.com/dekuNukem/Nintendo_Switch_Reverse_Engineering>
- 8BitDo support:
  <https://support.8bitdo.com/>
- GameSir:
  <https://www.gamesir.hk/>
