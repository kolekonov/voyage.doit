# Spec: Поддержка повторяющихся событий Google Calendar

## Проблема

Сейчас синхронизация с Google Calendar (`src/gcal/client.rs`, `src/gcal/sync.rs`) запрашивает события с `singleEvents=true` и `timeMin=today`, но без `timeMax` и без учёта `recurringEventId`. В результате Google разворачивает бесконечные повторяющиеся события (дни рождения, регулярные встречи) на десятки лет вперёд, и в `tasks` создаются десятки/сотни отдельных задач.

## Цели и ограничения

- Не писать собственный парсер `RRULE` (таймзоны, високосные годы, `EXDATE`, исключения) — использовать развёрнутые экземпляры Google Calendar (`singleEvents=true`).
- Ограничить горизонт полного синка и не плодить дубли в списке задач.
- Не портить события в Google Calendar при отметке повторяющейся задачи выполненной (`done`) или её удалении в TUI.
- Дать простой способ очистить уже накопившиеся дубли (`voyage-doit gcal resync`).
- Создание/редактирование правил повторения из самого `voyage.doit` остаётся вне скоупа.

## Архитектура и поведение

### 1. Модель данных и БД (`src/models.rs`, `src/db.rs`)

- В `Task` и таблицу `tasks` добавляется поле `gcal_recurring_event_id: Option<String>` (`TEXT`).
- Миграция при открытии БД (`init_schema_and_seed`): через `PRAGMA table_info(tasks)` проверяется наличие колонки `gcal_recurring_event_id`; если её нет, выполняется `ALTER TABLE tasks ADD COLUMN gcal_recurring_event_id TEXT` и создаётся индекс `idx_tasks_gcal_recurring ON tasks(gcal_recurring_event_id, deleted_at)`.

### 2. Клиент Google Calendar (`src/gcal/client.rs`)

- В `GCalEvent` добавляется поле `recurring_event_id: Option<String>` (`#[serde(rename = "recurringEventId")]`).
- `CalendarApi::list_events` принимает `time_max: Option<&str>`. В `HttpCalendarClient` параметр `timeMax` передаётся только при отсутствии `sync_token` (API запрещает `timeMin`/`timeMax` вместе с `syncToken`).
- Добавляется метод `CalendarApi::list_instances(&self, calendar_id: &str, recurring_event_id: &str, time_min: Option<&str>, time_max: Option<&str>) -> Result<ListEventsResult>` (HTTP `GET /calendars/{cal}/events/{recurringEventId}/instances` с `maxResults=10`).

### 3. Логика синхронизации (`src/gcal/sync.rs`)

1. **Горизонт полного синка:** при отсутствии `syncToken` (или после 410 Gone) `list_events` вызывается с `timeMin = today_start` и `timeMax = today_start + 365 дней` (`GCAL_SYNC_HORIZON_DAYS = 365`).
2. **Один ближайший активный экземпляр на серию:**
   - События без `recurring_event_id` обрабатываются как раньше.
   - События с `recurring_event_id` при pull фильтруются:
     - Если конкретный `event_id` уже существует в БД (включая выполненные `is_completed = 1`), дубль не создаётся (если активен — обновляется при `is_remote_newer`).
     - Если для данного `recurring_event_id` уже есть активная задача (`is_completed = 0 AND deleted_at IS NULL`) с другим `gcal_event_id`:
       - если пришедший экземпляр имеет более раннюю дату/время (`start`), существующая активная задача переключается на него (обновляются поля и `gcal_event_id`);
       - если более позднюю — экземпляр пропускается.
     - Если активной задачи для `recurring_event_id` нет, создаётся только **один** самый ранний (по `start`) экземпляр из батча, а остальные экземпляры той же серии пропускаются.
3. **Выполнение (`done`) и удаление в TUI:**
   - При локальном удалении или очистке `due_date` у задачи с `gcal_recurring_event_id.is_some()` удаляется/отвязывается только локальная запись, `api.delete_event` в Google Calendar **не вызывается**.
   - Когда повторяющаяся задача помечена выполненной (`is_completed = 1`), она остаётся в БД (чтобы помнить, что этот `gcal_event_id` уже выполнен). При следующем `sync_once`, если для этого `gcal_recurring_event_id` нет активной задачи, движок запрашивает `api.list_instances(..., today_start, horizon_end)` и создаёт самый ранний ещё не выполненный экземпляр (если такой есть в окне 365 дней).

### 4. UI и CLI (`src/ui.rs`, `src/gcal/cli.rs`)

- В `render_task_row` для задач с `gcal_recurring_event_id.is_some()` отображается индикатор `↻` рядом с заголовком (рядом с `≡`).
- В `voyage-doit gcal` добавляется подкоманда `resync`: удаляет из БД задачи с `gcal_event_id IS NOT NULL` (очищая накопившиеся дубли), сбрасывает `sync_token = None` в `gcal.json` и запускает `sync_once`.
