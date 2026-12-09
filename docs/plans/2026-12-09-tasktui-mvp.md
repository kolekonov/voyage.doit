# План реализации `tasktui` (MVP)

Спецификация: [SPEC.md](../../SPEC.md)
Режим процесса: облегчённый (основная сессия, TDD, поэтапные коммиты и обновление `## Прогресс` после каждого этапа).

## Прогресс

- Выполнено:
  - Этап 1 — Инициализация проекта, структура модулей и слой SQLite (`e76fbc8`)
  - Этап 2 — Состояние приложения и построение дерева задач (`d78b972`)
  - Этап 3 — Жизненный цикл терминала, рендеринг TUI и базовая навигация (`4d828f7`)
  - Этап 4 — RU/EN раскладка, `gg`, InlineInput, редактирование, переупорядочивание и Undo (`c20b3e4`)
- Следующий: Этап 5 — Умный парсер дат (`DateInput`), фильтры, сортировка и живой поиск
- Нерешённые проблемы:
  - Зависимости уже загружены в кэш (`cargo fetch`), поэтому в следующих сессиях используйте `--offline` (`cargo test --offline`, `cargo check --offline`, `cargo clippy --offline --all-targets`) — работает внутри песочницы.
  - Ветка `main` пока без коммитов (первый коммит сделан в `feat/mvp`); слияние в `main` — после завершения плана по решению владельца.

---

## Архитектура и соглашения

- **Имя пакета/бинарника:** `tasktui` (данные в `~/.local/share/tasktui/tasks.db` через `dirs::data_dir()`).
- **Модули:**
  - `src/models.rs` — структуры `Workspace`, `Task`, перечисления `Priority`, `FilterMode`, `SortMode`, `Mode`, `FocusPane`.
  - `src/db.rs` — инициализация SQLite (`WAL`, `foreign_keys = ON`, миграция, seed `"Inbox"`, purge при старте) и методы репозитория.
  - `src/tree.rs` — построение плоского списка `FlatTaskItem` для дерева и flat-режима, расчёт счётчиков и breadcrumbs.
  - `src/date.rs` — умный парсер даты/времени `parse_due_input` и классификация статуса даты (overdue / today / future).
  - `src/input.rs` — `normalize_ru_char` и UTF-8-безопасный `TextBuffer` с позицией курсора в байтах/символах.
  - `src/undo.rs` — `UndoStack` (лимит 50 шагов) и типы обратимых команд.
  - `src/app.rs` — состояние приложения `App`, диспетчеризация событий и бизнес-логика команд.
  - `src/tui.rs` — вход/выход alternate screen + raw mode + `panic::set_hook`.
  - `src/ui.rs` — рендеринг `Workspaces`, `Tasks`, `StatusBar` и модального окна `Help`.
  - `src/main.rs` — точка входа и главный цикл `crossterm` + `ratatui`.
- **Инварианты Phase 2 (Google Calendar):** никогда не удалять и не переиспользовать `gcal_event_id`, `updated_at`, `last_synced_at`, `deleted_at`; каждое изменение задачи/воркспейса обязано обновлять `updated_at = Utc::now().to_rfc3339()`.

---

## Этап 1 — Инициализация проекта, структура модулей и слой SQLite

**Цель:** Подготовить git-репозиторий, `Cargo.toml`, модели данных и полностью протестированный слой SQLite.

**Файлы:**
- `Cargo.toml` — зависимости: `ratatui`, `crossterm`, `rusqlite` (`features = ["bundled"]`), `uuid` (`features = ["v4"]`), `chrono` (`features = ["serde"]`), `dirs`, `anyhow`.
- `src/models.rs` — `Workspace`, `Task`, `NewTask`, `Priority` (`0..=3`).
- `src/db.rs` — `Database::open(path)` / `Database::open_in_memory()`, `init_schema_and_seed()`, `purge_orphaned_soft_deletes()`, CRUD для workspaces и tasks, `soft_delete_task_subtree(id)`, `restore_task_subtree(id)`, `soft_delete_workspace(id)`, `restore_workspace(id)`, `swap_task_positions(id_a, id_b)`, `swap_workspace_positions(id_a, id_b)`.
- `src/main.rs` — минимальный каркас с объявлением модулей.

**Тест-кейсы (TDD, `Database::open_in_memory()`):**
1. При первом запуске создаётся workspace `"Inbox"` с `position = 0` и непустым `id` (UUID v4).
2. Повторный вызов инициализации не создаёт дубликат `"Inbox"`.
3. Startup purge физически удаляет строки из `workspaces` и `tasks`, где `deleted_at IS NOT NULL AND gcal_event_id IS NULL`, и сохраняет строки, где `gcal_event_id IS NOT NULL`.
4. Создание workspace, создание корневой задачи и вложенной подзадачи (`parent_id`), выборка активных задач (`deleted_at IS NULL`) в порядке `position`.
5. Рекурсивный soft-delete задачи выставляет `deleted_at` и обновляет `updated_at` у задачи и всех её потомков (включая внуков); `restore_task_subtree` возвращает их обратно.
6. `swap_task_positions` и `swap_workspace_positions` меняют `position` местами и обновляют `updated_at` у обеих записей.
7. Каждая мутация (`rename`, `toggle_complete`, `set_priority`, `set_due`, `soft_delete`) обновляет `updated_at`.

**Проверки этапа:** `cargo check`, `cargo test db::`, `cargo clippy --all-targets`.

---

## Этап 2 — Состояние приложения и построение дерева задач

**Цель:** Реализовать чистую логику построения видимого списка задач (иерархия + flat-режим при фильтрах/сортировке/поиске) и подсчёта метрик.

**Файлы:**
- `src/models.rs` — `Mode`, `FocusPane`, `FilterMode`, `SortMode`.
- `src/tree.rs` — `FlatTaskItem { task, depth, has_children, parent_breadcrumb }`, `build_visible_tasks(tasks, filter, sort, search_query, show_completed, today)`, `workspace_active_count`, `workspace_completion_counts`, `selected_task_breadcrumb`.

**Тест-кейсы (TDD):**
1. Дерево `Root -> Child -> Grandchild` разворачивается в порядке DFS с `depth` 0, 1, 2 и корректным `has_children`.
2. Если `Root.is_collapsed == true`, в обычном режиме возвращается только `Root` с `has_children == true`.
3. При `show_completed == false` выполненные задачи исключаются (включая поддерево выполненного родителя в режиме дерева).
4. При `FilterMode != All`, `SortMode != Manual` или непустом `search_query` включается flat-режим: подходящая подзадача возвращается даже при свёрнутом родителе и имеет `parent_breadcrumb = Some("Root › Child › ")`.
5. `workspace_completion_counts` возвращает `(done, total)` только по активным (`deleted_at IS NULL`) задачам выбранного workspace; `selected_task_breadcrumb` строит `"Workspace / Root / Child"`.

**Проверки этапа:** `cargo check`, `cargo test tree::`, `cargo clippy --all-targets`.

---

## Этап 3 — Жизненный цикл терминала, рендеринг TUI и базовая навигация

**Цель:** Подключить `ratatui` + `crossterm`, реализовать безопасный вход/выход из raw mode с `panic::set_hook`, рендер двух панелей, статус-бара, модального окна `Help` и базовую навигацию.

**Файлы:**
- `src/tui.rs` — `TerminalGuard` (alternate screen + raw mode + `Drop`), установка `panic::set_hook`.
- `src/ui.rs` — отрисовка левой панели `Workspaces` (24%), правой панели `Tasks` (76%), статус-строки (`Length(1)`), попапа `Help`, палитры Tokyo Night / Catppuccin Dark и бейджей дат.
- `src/app.rs` — структура `App`, загрузка данных из `Database`, обработка `j`/`k`/`Down`/`Up`/`G`/`h`/`l`/`Left`/`Right`/`Tab`/`q`/`Ctrl+c`/`?`.
- `src/main.rs` — цикл чтения событий `crossterm::event::read()` и отрисовки.

**Тест-кейсы (TDD, `ratatui::backend::TestBackend`):**
1. Отрисовка пустого и заполненного `App` на экране `100x30` не паникует, отображает заголовки `Workspaces`, `Tasks`, бейджи `[Filter: All] [Sort: Manual]`, пилюлю ` NORMAL ` и счётчик `done/total`.
2. При `Mode::Help` поверх основного интерфейса рендерится модальное окно со списком горячих клавиш.
3. Навигация `j`/`k`/`G` перемещает курсор в активной панели в границах списка; `Tab` переключает фокус; `h`/`l` сворачивают/разворачивают узел или переходят между родителем, первым ребёнком и панелью `Workspaces`.

**Проверки этапа:** `cargo check`, `cargo test`, `cargo clippy --all-targets`.

---

## Этап 4 — RU/EN раскладка, `gg`, InlineInput, редактирование, переупорядочивание и Undo

**Цель:** Реализовать независимое от раскладки управление (RU/EN), двойное `gg`, inline-редактирование с UTF-8 курсором и стек отмены на 50 операций.

**Файлы:**
- `src/input.rs` — `normalize_ru_char(char) -> char`, `TextBuffer` (вставка, удаление слева/справа, перемещение курсора по символам UTF-8).
- `src/undo.rs` — `UndoAction` (`DeleteTask`, `DeleteWorkspace`, `ToggleComplete`, `RenameTask`, `RenameWorkspace`, `SwapTasks`, `SwapWorkspaces`, `SetPriority`, `SetDue`), `UndoStack` (ёмкость 50).
- `src/app.rs`, `src/ui.rs` — режимы `InlineInput` (`a`, `A`, `r`) с отрисовкой курсора `▏` в строке, команды `Space`, `d`, `u`, `J`, `K`, `p`, состояние `pending_g` для `gg`.

**Тест-кейсы (TDD):**
1. `normalize_ru_char` корректно маппит все 26 строчных и 26 заглавных букв ЙЦУКЕН→QWERTY, а также `'ю' => '.'`, `'.' => '/'`, `',' => '?'`; латиница и цифры проходят без изменений.
2. Последовательность `g` → `g` переводит курсор на индекс 0; `g` → `j` сбрасывает `pending_g` и сдвигает курсор вниз на 1.
3. `TextBuffer`: корректная работа `insert_char`, `backspace`, `delete`, `move_left`, `move_right`, `home`, `end` на строках с кириллицей и эмодзи.
4. `a` / `A` / `r` создают/переименовывают задачи и воркспейсы в БД; пустой `Enter` при создании отменяет операцию без записи в БД.
5. `d` делает soft-delete и выставляет статус `"Deleted (u to undo)"`; удаление последнего workspace заблокировано; `u` откатывает delete, toggle complete, rename, swap (`J`/`K`) и priority (`p`); стек обрезается на 50 элементах.

**Проверки этапа:** `cargo check`, `cargo test`, `cargo clippy --all-targets`.

---

## Этап 5 — Умный парсер дат (`DateInput`), фильтры, сортировка и живой поиск

**Цель:** Завершить функционал планирования (`t`, `f`, `s`, `/`, `.`, `Esc`), проверить release-сборку и провести финальное ревью ветки.

**Файлы:**
- `src/date.rs` — `parse_due_input`, `DueStatus` (`Overdue`, `Today`, `Future`, `None`), `classify_due_date`.
- `src/app.rs`, `src/tree.rs`, `src/ui.rs` — режим `DateInput` (`t` с предзаполнением, запись в `UndoStack`, ошибка `"Invalid date format"` в статус-баре), `.`/`ю` (видимость выполненных), `f` (цикл фильтров), `s` (цикл сортировки), `/` (режим `Search`), `Esc` (сброс поиска/фильтра).

**Тест-кейсы (TDD):**
1. `parse_due_input`: `""` → `(None, None)`; `"tod"`/`"today"` → сегодня; `"tom"`/`"tomorrow"` → завтра; `"+3d"` → +3 дня; `"2026-12-15"` → дата без времени; `"2026-12-15 14:30"` → дата и время; `"18:00"` с `existing_date = Some("2026-12-20")` → `("2026-12-20", Some("18:00"))`; `"18:00"` без `existing_date` → `(today, Some("18:00"))`; невалидные строки возвращают `Err`.
2. Фильтр `TodayAndOverdue` оставляет только задачи с `due_date <= today`; `Scheduled` оставляет задачи с `due_date.is_some()`.
3. Сортировка `DueDate` ставит задачи с датой перед задачами без даты (по возрастанию даты и времени); `Priority` сортирует по убыванию (`3 -> 0`).
4. Поиск `/` фильтрует по подстроке без учёта регистра (EN и RU), а `Esc` очищает `search_query` (повторный `Esc` сбрасывает фильтр в `All`).

**Финальные проверки:**
- `cargo fmt --check`
- `cargo clippy --all-targets`
- `cargo test`
- `cargo build --release`
- Ревью диффа ветки и обновление `docs/status.md`.
