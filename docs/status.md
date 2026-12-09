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

## Проверки (после последнего изменения кода)

- `cargo fmt --check` — пройдено
- `cargo clippy --offline --all-targets` — пройдено без предупреждений
- `cargo test --offline` — 35/35 тестов пройдены
- `cargo build --release --offline` — пройдено

## Окружение и незавершённое

- Работа в песочнице требует флага `--offline` для команд Cargo.
- Ветка `feat/mvp` не слита в `main` и не запушена (ждёт решения владельца).
- Фаза 2 (синхронизация с Google Calendar, контракт в `SPEC.md` §9) не начата.
