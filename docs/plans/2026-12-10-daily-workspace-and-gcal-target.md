# План: Daily-воркспейс и выбор целевого воркспейса для Google Calendar

Spec: `docs/specs/2026-12-10-daily-workspace-and-gcal-target-design.md`

## Прогресс

- Выполнено:
  - Этап 1 — Модель `WorkspaceKind`/`DailyConfig` и миграция БД
  - Этап 2 — Построение сгруппированного вида Daily-воркспейса
  - Этап 3 — UI для Daily-воркспейса и модалка настроек (`A`, `c`)
  - Этап 4 — Выбор целевого воркспейса для Google Calendar (TUI `C` + CLI `set-workspace`)
- Следующий: Все этапы плана выполнены (ожидает решения по коммиту)
- Нерешённые проблемы: нет

## Этапы

### Этап 1 — Модель `WorkspaceKind`/`DailyConfig` и миграция БД

- Файлы: `src/models.rs`, `src/db.rs`, `src/gcal/sync.rs` (обновление `resolve_target_workspace_id`).
- Изменения:
  - Добавить `WorkspaceKind` (`Regular`, `Daily`) и `DailyConfig` (`include_overdue`, `show_completed`, `excluded_workspace_ids`, `default_workspace_id`) в `src/models.rs`.
  - Расширить `Workspace` полями `kind` и `config`.
  - В `src/db.rs` добавить колонки `kind` и `config_json` в `workspaces`, таблицу `app_meta` для `daily_seeded`, методы `create_workspace_with_kind`, `update_workspace_config`, обновление `list_workspaces` / `create_workspace`.
  - При `init_schema_and_seed` однократно создавать `"Daily"` (`WorkspaceKind::Daily`), если `daily_seeded` не установлен.
  - Обновить `resolve_target_workspace_id` в `src/gcal/sync.rs`, чтобы игнорировать `WorkspaceKind::Daily`.
- Тест-кейсы (TDD):
  - Миграция существующей БД без `kind`/`config_json` и `app_meta` проходит успешно и создаёт `Daily` один раз.
  - Повторный `open` после удаления `Daily` не пересоздаёт его.
  - `update_workspace_config` сохраняет и читает `DailyConfig`.
  - `resolve_target_workspace_id` пропускает `Daily`-воркспейс и выбирает первый `Regular`.

### Этап 2 — Построение сгруппированного вида Daily-воркспейса

- Файлы: `src/tree.rs`, `src/app.rs`.
- Изменения:
  - В `src/tree.rs` добавить `DailyRow` (`SectionHeader`, `WorkspaceHeader`, `Task(usize)`) и функцию `build_daily_view(tasks, workspaces, config, sort, search_query, today) -> (Vec<FlatTaskItem>, Vec<DailyRow>)`.
  - Логика `build_daily_view`:
    - Фильтр по обычным воркспейсам, исключая `excluded_workspace_ids`.
    - Секция `Today` (`due_date == Some(today)`), сгруппированная по воркспейсам в порядке их `position`.
    - Секция `Overdue` (`due_date < Some(today)` и `!is_completed`), если `include_overdue == true`, сгруппированная по воркспейсам.
    - Учёт `show_completed` (для `Today`) и `search_query`.
  - В `App` добавить `daily_rows: Vec<DailyRow>` и вызывать `build_daily_view` в `rebuild_visible_tasks`, когда выбран `WorkspaceKind::Daily`.
  - При `a` в панели Tasks внутри `Daily` создавать задачу в `default_workspace_id` (или первом обычном воркспейсе) с `due_date = Some(today)`.
  - Запретить удаление последнего обычного воркспейса в `App` (даже если есть Daily).
- Тест-кейсы (TDD):
  - `build_daily_view` корректно разделяет `Today` и `Overdue`, группирует по воркспейсам, скрывает пустые группы, уважает `excluded_workspace_ids` и `include_overdue = false`.
  - Создание задачи по `a` внутри Daily создаёт задачу с `due_date == today` в `default_workspace_id` (или первом обычном).
  - Нельзя удалить последний обычный воркспейс, но можно удалить Daily-воркспейс и создать заново.

### Этап 3 — UI для Daily-воркспейса и модалка настроек (`A`, `c`)

- Файлы: `src/models.rs` (`Mode::DailyConfig`), `src/app.rs`, `src/ui.rs`.
- Изменения:
  - В панели Workspaces:
    - `A` — создать Daily-воркспейс (`InlineTarget::CreateDailyWorkspace`).
    - `c` на Daily-воркспейсе — открыть `Mode::DailyConfig`.
    - Отрисовка метки `◈` у Daily-воркспейса и счётчика задач для него.
  - В `render_tasks` при `WorkspaceKind::Daily` рендерить `app.daily_rows` (заголовки секций `Today` / `Overdue`, заголовки воркспейсов `── Name ──`, задачи с подсветкой `selected_task_idx`).
  - В `src/ui.rs` добавить отрисовку модалки `DailyConfig` (включение просроченных, выполненных, выбор дефолтного воркспейса, чекбоксы исключённых воркспейсов) и обновить Help (`?`).
- Тест-кейсы (TDD):
  - Нажатие `A` в Workspaces создаёт Daily-воркспейс.
  - Нажатие `c` на Daily-воркспейсе открывает `Mode::DailyConfig`, переключение опций обновляет `DailyConfig` в БД.
  - UI-тест рендера Daily-воркспейса показывает секции `Today`, `Overdue` и заголовки воркспейсов.

### Этап 4 — Выбор целевого воркспейса для Google Calendar (TUI + CLI)

- Файлы: `src/app.rs`, `src/ui.rs`, `src/gcal/cli.rs`.
- Изменения:
  - В `App`: загрузка `gcal_target_workspace_id` из `gcal.json`, хоткей `g` в панели Workspaces для назначения текущего обычного воркспейса целевым и сохранения `gcal.json`.
  - В `render_workspaces`: отображение метки `[G]` у целевого воркспейса для GCal.
  - В `src/gcal/cli.rs`: подкоманда `voyage-doit gcal set-workspace <name>` (с проверкой, что воркспейс `Regular`) и вывод имени целевого воркспейса в `gcal status`.
  - Обновить Help (`?`) с описанием `A`, `c`, `g`.
- Тест-кейсы (TDD):
  - Хоткей `g` на обычном воркспейсе обновляет `workspace_id` в `gcal.json`, на Daily — показывает ошибку в статусе.
  - CLI `parse_args` распознаёт `gcal set-workspace Work`.
  - `cmd_set_workspace` обновляет `gcal.json` и отклоняет Daily-воркспейс.
