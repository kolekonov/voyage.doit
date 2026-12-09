# План: Markdown-описание задачи и модальное окно

## Прогресс

- Выполнено:
  - Этап 1 — БД (`set_task_notes`), Undo (`UpdateTaskNotes`) и `MultiLineBuffer` (`80f9bba`)
  - Этап 2 — Markdown-парсер и рендерер в `ratatui::text::Line` (`b347238`)
  - Этап 3 — Состояние модалки и обработка клавиш в `App` (`a3069af`)
  - Этап 4 — Отрисовка модалки, индикатора и справки в `UI` (`12f0227`)
- Следующий: Все этапы плана выполнены
- Нерешённые проблемы: нет

---

## Этапы

### Этап 1. БД, Undo и многострочный буфер

- **Файлы**: `src/db.rs`, `src/undo.rs`, `src/input.rs`
- **Что сделать**:
  - В `Database` добавить `set_task_notes(&self, id: &str, notes: Option<&str>) -> Result<()>` (пустая/пробельная строка нормализуется в `None`, обновляются `updated_at` и `sync_status = 'dirty'`).
  - В `UndoAction` добавить `UpdateTaskNotes { task_id, prev_notes, new_notes }`.
  - В `src/input.rs` реализовать `MultiLineBuffer`: хранение строк, UTF-8 курсор (`row`, `col`), `insert_char`, `insert_newline`, `backspace`, `delete`, `move_left/right/up/down`, `home/end`, `text()`, `handle_key(KeyEvent)`.
- **Тест-кейсы (TDD)**:
  - `db`: сохранение непустого `notes`, перезапись, очистка пробельной строкой в `None`, проверка `sync_status = 'dirty'`.
  - `input`: ввод UTF-8 (RU/EN), перенос строки (`Enter`), склейка строк при `Backspace` в начале строки и `Delete` в конце строки, перемещение курсора вверх/вниз с зажатием колонки по длине строки, `Home`/`End`.

### Этап 2. Markdown-парсер и рендерер в `ratatui::text::Line`

- **Файлы**: `src/markdown.rs`, `src/lib.rs` (или `src/main.rs` — подключить модуль)
- **Что сделать**:
  - Реализовать `render_markdown(input: &str) -> Vec<Line<'static>>`:
    - заголовки `#`, `##`, `###`;
    - маркированные, нумерованные списки и чекбоксы `- [ ]` / `- [x]`;
    - цитаты `> `;
    - разделители `---` / `***`;
    - блоки кода ` ``` `;
    - inline-разметка: `**bold**`, `*italic*`, `` `code` ``, `[text](url)`.
- **Тест-кейсы (TDD)**:
  - Заголовки разных уровней получают соответствующие стили.
  - Чекбоксы `- [ ]` и `- [x]` рендерятся с `☐` и `☑`.
  - Блок кода ` ``` ` не парсит `**bold**` внутри себя.
  - Inline-разметка корректно разбивает строку на `Span` с нужными `Modifier`/`Color`, включая кириллицу и незакрытые маркеры без паники.

### Этап 3. Состояние модалки и обработка клавиш в `App`

- **Файлы**: `src/models.rs`, `src/app.rs`
- **Что сделать**:
  - Добавить `Mode::DescriptionView` и `Mode::DescriptionEdit` в `Mode`.
  - Добавить `DescriptionModalState` в `App`.
  - В `Normal` (при `FocusPane::Tasks`): `Enter` открывает `DescriptionView` для выбранной задачи.
  - В `DescriptionView`: скролл (`j`/`k`/стрелки/`PgUp`/`PgDn`/`g`/`G`, RU/EN), `e`/`i` → `DescriptionEdit`, `Esc`/`q`/`Enter` → `Normal`.
  - В `DescriptionEdit`: делегирование ввода в `MultiLineBuffer`, `Ctrl+S` сохраняет в БД + пушит `UndoAction::UpdateTaskNotes` + закрывает в `Normal`, `Esc` отменяет изменения и возвращает в `DescriptionView`.
  - Поддержать откат `UndoAction::UpdateTaskNotes` в `apply_undo`.
- **Тест-кейсы (TDD)**:
  - `Enter` на задаче открывает `DescriptionView`, на пустом списке не падает и не меняет режим.
  - `e` переводит в `DescriptionEdit`, ввод текста + `Ctrl+S` сохраняет `notes` в БД и возвращает в `Normal`.
  - `Esc` в `DescriptionEdit` отменяет изменения и возвращает в `DescriptionView`.
  - `u` в `Normal` откатывает изменение `notes` в БД.
  - Сохранение пустого/пробельного текста очищает `notes` в `None`.

### Этап 4. Отрисовка модалки, индикатора и справки в `UI`

- **Файлы**: `src/ui.rs`
- **Что сделать**:
  - В строке задачи отображать индикатор `≡` при наличии непустого `notes`.
  - Реализовать `render_description_modal`:
    - в `DescriptionView` — заголовок задачи, отрендеренный Markdown (`render_markdown`) или плейсхолдер, скролл, футер с подсказкой клавиш (`e/i: ред. | j/k: скролл | Esc/q: закрыть`);
    - в `DescriptionEdit` — многострочный редактор с видимым курсором, автоскроллом по строке курсора, футером (`Ctrl+S: сохранить | Esc: отмена`).
  - Обновить `status_bar` и `render_help_modal` (добавить `Enter` — описание задачи).
- **Тест-кейсы (TDD)**:
  - Рендер `TestBackend` для задачи с `notes` содержит `≡`.
  - Рендер `DescriptionView` с пустым `notes` показывает плейсхолдер, с Markdown — отрендеренный текст.
  - Рендер `DescriptionEdit` показывает текст и подсказку `Ctrl+S`.
