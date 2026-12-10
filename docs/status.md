# Статус проекта `tasktui`

## Текущее состояние

MVP (`docs/plans/2026-12-09-tasktui-mvp.md`) реализован полностью в ветке `feat/mvp`:
- SQLite-хранилище (`workspaces`, `tasks` с иерархией `parent_id`, `soft-delete`, `sync_status`, `google_event_id`, `updated_at`) — `src/db.rs`
- Дерево задач, плоский режим при фильтре/сортировке/поиске, счётчики и хлебные крошки — `src/tree.rs`
- Независимая от RU/EN раскладки обработка команд и UTF-8 `TextBuffer` — `src/input.rs`
- Стек отмены на 50 шагов (`UndoStack`) — `src/undo.rs`
- Умный парсер дат (`tod`, `tom`, `+Nd`, `YYYY-MM-DD`, `YYYY-MM-DD HH:MM`, `HH:MM`) — `src/date.rs`
- TUI на `ratatui` + `crossterm` с `TerminalGuard` и panic-hook — `src/tui.rs`, `src/ui.rs`, `src/app.rs`
- Markdown-описание задач (`tasks.notes`), модальное окно просмотра/редактирования по `Enter`, многострочный `MultiLineBuffer` и индикатор `≡` в списке задач (ветка `feat/task-description`) — `src/markdown.rs`, `src/input.rs`, `src/ui.rs`, `src/app.rs`
- Двусторонняя синхронизация с Google Calendar (`gcal.json`, OAuth2 Desktop flow, CLI `voyage-doit gcal ...`, фоновый поллинг раз в 60 сек, хоткей `S` в TUI) в ветке `feat/gcal-sync` — `src/gcal/*`, `src/db.rs`, `src/app.rs`, `src/ui.rs`, `src/main.rs`
- Поддержка повторяющихся событий Google Calendar (горизонт `timeMax` +365 дней, один ближайший экземпляр на `recurringEventId`, подтягивание следующего экземпляра после `done` через `list_instances`, индикатор `↻` в UI и `voyage-doit gcal resync`) в ветке `feat/gcal-recurring`
- Гибкий Daily-воркспейс (`Today` + `Overdue` с группировкой по воркспейсам, создание по `A`, настройки по `c`, удаление/пересоздание) и выбор целевого воркспейса для Google Calendar (хоткей `C` в TUI с индикатором `[G]`, CLI `voyage-doit gcal set-workspace <name>`) в ветке `feat/daily-workspace-gcal-target`

## Проверки (после последнего изменения кода)

- `cargo fmt --check` — пройдено
- `cargo clippy --offline --all-targets -- -D warnings` — пройдено без предупреждений
- `cargo test --offline` — 67/67 тестов пройдены
- `cargo build --release --offline` — пройдено

## Окружение и незавершённое

- Работа в песочнице требует флага `--offline` для команд Cargo.
- Ветка `feat/gcal-sync` содержит незакоммиченные изменения интеграции с Google Calendar (ждёт решения владельца).
- Для реальной синхронизации требуется OAuth2 `credentials.json` (или `client_id` + `client_secret`) через `voyage-doit gcal setup`.
