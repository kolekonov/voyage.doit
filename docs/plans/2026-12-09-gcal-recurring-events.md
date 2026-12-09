# План: Поддержка повторяющихся событий Google Calendar

Spec: `docs/specs/2026-12-09-gcal-recurring-events-design.md`

## Прогресс

- Выполнено:
  - Этап 1 — Модель, миграция БД и `CalendarApi` (`78367d8`)
  - Этап 2 — Движок синхронизации (`src/gcal/sync.rs`) (`78367d8`)
  - Этап 3 — Индикатор в UI (`↻`) и команда `voyage-doit gcal resync` (`78367d8`)
- Следующий: Все этапы плана выполнены
- Нерешённые проблемы: нет

## Этапы

### Этап 1 — Модель, миграция БД и `CalendarApi`

- Файлы: `src/models.rs`, `src/db.rs`, `src/gcal/client.rs`, `src/gcal/sync.rs` (обновление вызовов и `MockApi`).
- Изменения:
  - Добавить `pub gcal_recurring_event_id: Option<String>` в `Task` и маппинг `row_to_task` / `TASK_COLUMNS`.
  - В `Database::init_schema_and_seed` добавить миграцию колонки `gcal_recurring_event_id` и индекс `idx_tasks_gcal_recurring`.
  - Добавить/обновить методы `Database`:
    - `create_task_from_gcal` и `update_task_from_gcal` (принимают `gcal_recurring_event_id: Option<&str>`),
    - `find_task_by_gcal_event_id_any` (ищет среди активных и выполненных не удалённых задач),
    - `find_active_task_by_gcal_recurring_id`,
    - `switch_task_gcal_event` (обновление `gcal_event_id` и полей при более раннем экземпляре),
    - `list_completed_recurring_ids_without_active`,
    - `clear_synced_gcal_tasks` (для `resync`).
  - В `GCalEvent` добавить `recurring_event_id: Option<String>`.
  - Обновить `CalendarApi::list_events` (добавить `time_max: Option<&str>`) и добавить `CalendarApi::list_instances`.
- Тест-кейсы (TDD):
  - Миграция существующей БД без колонки `gcal_recurring_event_id` проходит без ошибок.
  - Поиск активного экземпляра по `gcal_recurring_event_id` игнорирует `is_completed = 1` и `deleted_at IS NOT NULL`.
  - `list_completed_recurring_ids_without_active` возвращает серию только если нет активного экземпляра.
  - Десериализация `GCalEvent` корректно читает `recurringEventId`.

### Этап 2 — Движок синхронизации (`src/gcal/sync.rs`)

- Файлы: `src/gcal/sync.rs`.
- Изменения:
  - Ограничить полный синк окном `time_max = today_start + 365 дней`.
  - При `list_tasks_pending_gcal_delete`: для `gcal_recurring_event_id.is_some()` не вызывать `api.delete_event`, удалять/отвязывать только локально.
  - При pull: дедупликация по `recurring_event_id` — сохранять только один самый ранний активный экземпляр; при поступлении более раннего экземпляра переключать активную задачу на него; более поздние игнорировать.
  - После pull: для выполненных повторяющихся задач без активного экземпляра вызывать `api.list_instances` и подтягивать следующий ближайший невыполненный экземпляр.
- Тест-кейсы (TDD):
  - Initial sync передаёт `timeMax` (около +365 дней от `timeMin`).
  - При получении 5 экземпляров одного `recurringEventId` создаётся только 1 задача — с самой ранней датой.
  - При инкрементальном sync более поздний экземпляр того же `recurringEventId` пропускается, а более ранний обновляет активную задачу.
  - Выполнение (`is_completed = 1`) повторяющейся задачи не удаляет событие в `MockApi`, а следующий `sync_once` подтягивает следующий экземпляр через `list_instances`.
  - Удаление (`soft_delete`) повторяющейся задачи локально не вызывает `api.delete_event`.

### Этап 3 — Индикатор в UI и команда `gcal resync`

- Файлы: `src/ui.rs`, `src/gcal/cli.rs`.
- Изменения:
  - В `render_task_row` показывать значок `↻` для задач с `gcal_recurring_event_id.is_some()`.
  - В `src/gcal/cli.rs` добавить подкоманду `resync` (помощь, парсинг, выполнение: очистка синхронизированных задач, сброс `sync_token`, запуск `sync_once`).
- Тест-кейсы (TDD):
  - UI-тест: задача с `gcal_recurring_event_id = Some(...)` рендерит индикатор `↻`.
  - CLI-тест: `parse_args` распознаёт `voyage-doit gcal resync`.
  - Юнит-тест `clear_synced_gcal_tasks` удаляет задачи с `gcal_event_id IS NOT NULL` и не трогает локальные задачи без `gcal_event_id`.
