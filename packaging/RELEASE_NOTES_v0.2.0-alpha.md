# FlyStation v0.2.0-alpha

Early alpha. Linux x86_64 AppImage bundles the GUI, daemon and CLI. 496 automated
tests; clippy `-D warnings` and fmt clean on linux-gnu and windows-msvc.
Hardware-verified paths are listed in the README; other device paths are
experimental. Device-config writes follow a backup → write → read-back →
rollback safety model. Use at your own risk.

Includes everything from v0.1.1-alpha (with the 2026-12-18 audit rebuild:
graceful daemon shutdown, IPC hardening, config-write gate fixes).

## Highlights since v0.1.1-alpha

- **Inner + outer deadzone** (new): one slider with two handles — the left sets
  the inner deadzone, the right the outer one. Beyond the outer threshold the
  input reaches full travel early; between the thresholds the range is stretched
  linearly. For **sticks and triggers**, with manual numeric entry and an outer
  ring on the stick diagram. Old profiles are unchanged (outer defaults to 1.0 =
  off).
- **Stick filtering, jitter ↔ smooth** (new): a per-stick slider analogous to
  GameSir Nexus "RC filtering". Smooth side — a dt-based low-pass (time constant
  up to 150 ms, independent of the 100/200/1000 Hz report rate) that suppresses
  stick noise at the cost of a small lag on flicks; jitter side — a high-boost
  that sharpens fast movements (noisier). Applied before deadzone/curve.
  **No artificial dither is added** — the micro-jitter some vendors shipped
  became an aim-assist exploit (Apex/CDL bans) and was removed; we deliberately
  do not reproduce it.
- **Bundled rumble library** (new): 12 ready patterns with short descriptions —
  `pistol`, `rifle` (looped), `burst` (3-round), `shotgun`, `sniper`,
  `machinegun` (looped), `explosion`, `heartbeat` (looped), `engine` (looped),
  `phone` (looped), `notify`, `sword`. The daemon seeds them into your library
  **once per name**: patterns you delete or replace never come back. Descriptions
  are shown in the library list and editable in the panel. Preview with
  "Listen"/"Stop"; assign to a button in the layout inspector.
- **Honest polling-rate card**: the setting is the daemon's **host-side
  processing rate** (decimation), not the pad's report rate. Flydigi V1 has no
  device-side report-rate command; a Vader 2 streams ~100 Hz (DInput) / ~200 Hz
  (XInput), so options above that cannot speed the pad up. The card now says so
  and warns when the target exceeds the measured stream.
- **Thin embedded scrollbar** in the settings panels: 4 px, reserves its own
  space and never overlaps the controls; hidden when there is nothing to scroll.
- **Layer guide + layer UI fixes**: new `docs/LAYERS.md` / `LAYERS.en.md` — how
  Shift layers work (hold-only, no inheritance, chains/nesting, zone Shift,
  resets on layer change), a UI quick start and FAQ. Fixed: creating an 11th
  layer used to produce an unappliable draft (the 10-layer limit is now enforced
  with a hint); deleting a layer used to leave dangling Shift references (now
  refused with a list of the referencing buttons/zones).

## Download

`FlyStation-0.2.0-alpha-x86_64.AppImage` (asset below).

```bash
chmod +x FlyStation-0.2.0-alpha-x86_64.AppImage
./FlyStation-0.2.0-alpha-x86_64.AppImage
```

Needs a desktop session (X11/Wayland client libraries come from the host). For
full functionality install the contrib files once (udev rule, root helper,
environment.d) — see the README. The AppImage does not install system integration.

---

# FlyStation v0.2.0-alpha (русский)

Ранняя альфа. AppImage для Linux x86_64 содержит GUI, демон и CLI. 496 автотестов;
clippy `-D warnings` и fmt чистые на linux-gnu и windows-msvc. Проверенные на
железе пути перечислены в README; остальные пути устройств — experimental.
Запись конфигурации устройства идёт по модели безопасности backup → write →
read-back → rollback. Используйте на свой риск.

Включает всё из v0.1.1-alpha (с пересборкой после аудита 2026-12-18: graceful
shutdown демона, ужесточение IPC, фиксы гейта записи конфига).

## Главное относительно v0.1.1-alpha

- **Внутренняя + наружная мёртвая зона** (новое): один слайдер с двумя ручками —
  левая задаёт внутреннюю зону, правая наружную. От наружного порога вход даёт
  полный ход раньше физического конца; между порогами диапазон растягивается
  линейно. Для **стиков и триггеров**, с ручным вводом чисел и кольцом наружной
  зоны на схеме стика. Старые профили не меняются (наружная по умолчанию 1.0 =
  выключена).
- **Фильтрация стиков jitter ↔ smooth** (новое): слайдер на каждый стик, аналог
  «RC filtering» из GameSir Nexus. Сторона smooth — dt-based low-pass (постоянная
  времени до 150 мс, не зависит от частоты репортов 100/200/1000 Гц), гасит шум
  стика ценой небольшого лага на фликах; сторона jitter — high-boost, заостряет
  резкие движения (шумнее). Применяется до мёртвой зоны/кривой. **Искусственный
  dither не добавляется** — микроджиттер некоторых вендоров стал aim-assist-
  эксплойтом (баны в Apex/CDL) и был убран; мы сознательно его не повторяем.
- **Встроенная библиотека вибрации** (новое): 12 готовых паттернов с короткими
  описаниями — `pistol` (пистолет), `rifle` (автомат, цикл), `burst` (очередь по
  3), `shotgun` (дробовик), `sniper` (снайперская), `machinegun` (пулемёт, цикл),
  `explosion` (взрыв), `heartbeat` (сердцебиение, цикл), `engine` (двигатель,
  цикл), `phone` (звонок, цикл), `notify` (уведомление), `sword` (удар мечом).
  Демон добавляет их в вашу библиотеку **однократно по имени**: удалённые или
  заменённые вами паттерны не воскрешаются. Описания видны в списке библиотеки и
  редактируются в панели. Превью — «Прослушать»/«Стоп»; назначение на кнопку —
  инспектор раскладки.
- **Честная карточка частоты опроса**: настройка — это **частота обработки
  демоном** (хост-децимация), а не частота репортов пада. У Flydigi V1 нет
  device-side команды частоты; Vader 2 шлёт ~100 Гц (DInput) / ~200 Гц (XInput),
  поэтому опции выше не могут ускорить пад. Карточка теперь прямо это говорит и
  предупреждает, когда цель выше измеренного потока.
- **Тонкий встроенный скроллбар** в панелях настроек: 4 px, резервирует своё
  место и никогда не перекрывает настройки; скрыт, когда нечего прокручивать.
- **Инструкция по слоям + фиксы UI слоёв**: новые `docs/LAYERS.md` /
  `LAYERS.en.md` — как работают Shift-слои (только удержание, нет наследования,
  цепочки/вложенность, зонный Shift, сбросы при смене слоя), быстрый старт в UI
  и FAQ. Исправлено: создание 11-го слоя делало черновик неприменимым (лимит 10
  теперь проверяется с подсказкой); удаление слоя оставляло висячие Shift-ссылки
  (теперь отказ со списком ссылающихся кнопок/зон).

## Загрузка

`FlyStation-0.2.0-alpha-x86_64.AppImage` (ассет ниже).

```bash
chmod +x FlyStation-0.2.0-alpha-x86_64.AppImage
./FlyStation-0.2.0-alpha-x86_64.AppImage
```

Нужна графическая сессия (клиентские библиотеки X11/Wayland берутся из хоста).
Для полной функциональности установите contrib-файлы (udev-правило,
root-помощник, environment.d) — см. README. AppImage не устанавливает системную
интеграцию.