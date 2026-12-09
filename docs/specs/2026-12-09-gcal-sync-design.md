# Спецификация: Интеграция с Google Calendar (`gcal-sync`)

**Дата:** 2026-12-09
**Статус:** Черновик (согласование)
**Основание:** [SPEC.md §9](../../SPEC.md#9-phase-2-contract-do-not-implement-yet-preserve-schema)

---

## 1. Цель и требования

Добавить двустороннюю фоновую синхронизацию задач `voyage-doit` с Google Calendar и минималистичное управление через терминал:

1. **Автоматический push:** как только у задачи появляется `due_date`, она синхронизируется в Google Calendar (создание/обновление события). При снятии даты (`due_date = NULL`) или удалении задачи событие удаляется из календаря.
2. **Синхронизируемые поля:** заголовок (`title` ↔ `summary`), описание (`notes` ↔ `description`), дата/время (`due_date` + `due_time` + `duration_minutes` ↔ `start`/`end`).
3. **Периодический pull:** при запуске TUI и каждые 60 секунд фоновый воркер опрашивает Google Calendar; новые и изменённые события появляются/обновляются в трекере, удалённые в календаре — soft-delete в трекере.
4. **Минималистичный CLI:** настройка, проверка статуса, ручной синк и отключение через подкоманды `voyage-doit gcal ...`.

---

## 2. Авторизация и конфигурация

### 2.1. Хранение конфигурации
Файл `gcal.json` в директории данных приложения (`dirs::data_dir()/voyage-doit/gcal.json`, рядом с `voyage-doit.db`), права доступа `0600` на Unix:

- `enabled: bool`
- `client_id: String`, `client_secret: String`
- `refresh_token: Option<String>`
- `access_token: Option<String>`, `token_expires_at: Option<String>` (RFC3339)
- `calendar_id: String` (по умолчанию `"primary"`)
- `workspace_id: Option<String>` (по умолчанию `None` → первый активный workspace `"Inbox"`)
- `sync_token: Option<String>` (токен инкрементальной синхронизации Google Calendar)
- `last_sync_at: Option<String>`

### 2.2. OAuth2 Flow (Desktop)
- Пользователь предоставляет свой `credentials.json` (из Google Cloud Console, тип Desktop) или вводит `client_id` и `client_secret` в терминале.
- `voyage-doit gcal setup` поднимает временный локальный TCP-сервер (`127.0.0.1:0`), открывает URL авторизации (`scope=https://www.googleapis.com/auth/calendar`, `access_type=offline`, `prompt=consent`) через `open`/`xdg-open` (с выводом ссылки в терминал как fallback), получает `code` из callback и обменивает его на `access_token` + `refresh_token`.
- Обновление истёкшего `access_token` выполняется автоматически по `refresh_token` перед запросами к API.

---

## 3. CLI-команды

Без аргументов `voyage-doit` запускает TUI (поведение по умолчанию сохраняется).

- `voyage-doit gcal setup [--credentials <path>] [--calendar <id>] [--workspace <name>]` — настройка OAuth2 и параметров синка.
- `voyage-doit gcal status` — статус интеграции (вкл/выкл, календарь, целевой workspace, время последнего синка).
- `voyage-doit gcal sync` — одноразовая синхронизация из терминала с отчётом.
- `voyage-doit gcal enable` / `voyage-doit gcal disable` — включение/пауза фоновой синхронизации.
- `voyage-doit gcal logout` — удаление токенов из `gcal.json`.

---

## 4. Маппинг полей и двусторонняя синхронизация

### 4.1. Маппинг `Task` ↔ `GCalEvent`
| Поле в `Task` | Поле в `GCalEvent` | Правило |
|---|---|---|
| `title` | `summary` | Прямое соответствие; при пустом `summary` в GCal → `"(Без названия)"` |
| `notes` | `description` | `Option<String>`; пустая строка нормализуется в `None` |
| `due_date`, `due_time = NULL` | `start.date`, `end.date` | All-Day Event; `end.date = due_date + 1 день` (exclusive в GCal) |
| `due_date`, `due_time = HH:MM` | `start.dateTime`, `end.dateTime` | Локальная таймзона в RFC3339; `end = start + duration_minutes` (по умолчанию 60 мин) |

### 4.2. Алгоритм цикла синхронизации (`sync_once`)
1. **Push удалений и снятых дат:**
   Задачи с `gcal_event_id IS NOT NULL` и (`deleted_at IS NOT NULL` или `due_date IS NULL`):
   - `events.delete` в GCal (`404`/`410` считаются успехом).
   - Если `deleted_at IS NOT NULL` — физический `DELETE FROM tasks WHERE id = ?`.
   - Если `due_date IS NULL` — сброс `gcal_event_id = NULL`, `last_synced_at = NULL`.
2. **Push созданий и обновлений:**
   Задачи с `deleted_at IS NULL AND due_date IS NOT NULL AND (last_synced_at IS NULL OR updated_at > last_synced_at)`:
   - Если `gcal_event_id IS NULL` → `events.insert`, запись `gcal_event_id` и `last_synced_at`.
   - Если `gcal_event_id IS NOT NULL` → `events.patch`, обновление `last_synced_at`.
3. **Pull из Google Calendar:**
   - Первый запрос (без `sync_token`): `events.list` с `timeMin` = начало сегодняшнего дня в локальной таймзоне, `singleEvents = true`.
   - Последующие запросы: `events.list` с `syncToken`. При ответе `410 Gone` (устаревший токен) — сброс `sync_token` и повторный начальный запрос.
   - Для события со `status == "cancelled"`: находим задачу по `gcal_event_id`, выполняем `soft_delete` и очищаем `gcal_event_id = NULL` (чтобы не слать повторный `delete` в GCal).
   - Для активного события:
     - Если задачи с таким `gcal_event_id` нет в БД — создаём новую задачу в настроенном `workspace_id` (`parent_id = NULL`, `position` в конец списка).
     - Если задача есть — разрешение конфликта по принципу **last-write-wins**: если `event.updated > task.updated_at`, обновляем `title`, `notes`, `due_date`, `due_time`, `duration_minutes` и ставим `last_synced_at`.
   - Сохраняем новый `next_sync_token` в `gcal.json`.

---

## 5. Фоновый воркер и TUI

- В `Database::open` включается `PRAGMA busy_timeout = 5000;` для безопасного одновременного доступа из TUI и фонового потока (в дополнение к `WAL`).
- При старте TUI, если `gcal.json` настроен и `enabled == true`, запускается фоновый поток (`std::thread::spawn`):
  - сразу выполняет первую синхронизацию;
  - далее раз в 60 секунд (или немедленно по команде `SyncNow`) повторяет цикл синка.
- В `main.rs` цикл событий переходит с блокирующего `event::read()` на `event::poll(200ms)` + неблокирующую проверку канала `Receiver<SyncEvent>`.
- При получении `SyncEvent::Completed` с изменениями `App` перезагружает список задач из БД (сохраняя текущее выделение и режим, если пользователь не в `InlineInput`/`DateInput`/`DescriptionEdit`).
- В `Normal` режиме хоткей `S` запускает принудительную синхронизацию; в нижней/верхней строке отображается компактный статус (`GCal: ok` / `GCal: sync...` / `GCal: err`).
