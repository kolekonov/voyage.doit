<div align="center">

# voyage-doit

**A fast, keyboard-driven terminal (TUI) task manager built in Rust with SQLite storage, flexible Daily view, and two-way Google Calendar sync.**

Локальный консольный (TUI) трекер задач на Rust с хранением в SQLite, гибким Daily-представлением и двусторонней синхронизацией с Google Calendar.

[![GitHub Release](https://img.shields.io/github/v/release/kolekonov/voyage.doit?style=flat-square&color=blue)](https://github.com/kolekonov/voyage.doit/releases/latest)
[![Platforms](https://img.shields.io/badge/platform-macOS%20arm64%20%7C%20Linux%20x86__64-lightgrey?style=flat-square)](https://github.com/kolekonov/voyage.doit/releases)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-orange?style=flat-square)](https://www.rust-lang.org/)

[Install from Release (EN)](#-english) · [Установка из релиза (RU)](#-русский) · [Build from Source](#-build-from-source--сборка-из-исходников) · [Google Calendar](#-google-calendar-sync) · [Keybindings](#-keybindings--управление-в-tui)

</div>

---

## ✨ Features / Возможности

- **Workspaces & Infinite Subtasks** — nested task tree, collapsible branches, manual reordering (`J`/`K`), and up to 50-step undo (`u`).
- **Daily Workspace (`◈`)** — unified view of **Today** and **Overdue** tasks grouped by workspace, with flexible settings (`c`: overdue, completed, default target workspace, excluded workspaces).
- **Dates, Filters, Sorting & Search** — smart date input (`tod`, `tom`, `+3d`, `YYYY-MM-DD`, `YYYY-MM-DD HH:MM`, `HH:MM`), filters (`All` / `Today & Overdue` / `Scheduled`), sorting (`Manual` / `DueDate` / `Priority`), live search (`/`).
- **Markdown Notes** — multiline task descriptions (`Enter`, `≡` indicator).
- **Layout-Independent Controls** — keybindings work identically on EN and RU keyboard layouts.
- **Two-Way Google Calendar Sync** — background polling (every 60s) and manual sync (`S`), recurring events support (`↻`), configurable target workspace (`C` in TUI or `gcal set-workspace` in CLI, `[G]` badge).

---

## 📦 Installation (GitHub Releases)

Pre-built binaries are automatically published on [GitHub Releases](https://github.com/kolekonov/voyage.doit/releases/latest) for **macOS (Apple Silicon)** and **Linux (x86_64)**. Release builds already include embedded Google Calendar OAuth credentials.

### 🇬🇧 English

#### macOS (Apple Silicon / `arm64`)

```bash
curl -fsSL https://github.com/kolekonov/voyage.doit/releases/latest/download/voyage-doit-macos-arm64.tar.gz | tar -xz
chmod +x voyage-doit
xattr -d com.apple.quarantine voyage-doit 2>/dev/null || true
sudo mv voyage-doit /usr/local/bin/voyage-doit
```

#### Linux (`x86_64`)

```bash
curl -fsSL https://github.com/kolekonov/voyage.doit/releases/latest/download/voyage-doit-linux-x86_64.tar.gz | tar -xz
chmod +x voyage-doit
sudo mv voyage-doit /usr/local/bin/voyage-doit
```

> **Tip:** To install without `sudo`, move the binary to `~/.local/bin/` (make sure it is in your `PATH`):
> ```bash
> mkdir -p ~/.local/bin && mv voyage-doit ~/.local/bin/
> ```

Run the app:

```bash
voyage-doit
```

---

### 🇷🇺 Русский

Готовые бинарные файлы автоматически публикуются в разделе [GitHub Releases](https://github.com/kolekonov/voyage.doit/releases/latest) для **macOS (Apple Silicon)** и **Linux (x86_64)**. В релизные сборки уже вшиты OAuth-ключи для входа в Google Calendar.

#### macOS (Apple Silicon / `arm64`)

```bash
curl -fsSL https://github.com/kolekonov/voyage.doit/releases/latest/download/voyage-doit-macos-arm64.tar.gz | tar -xz
chmod +x voyage-doit
xattr -d com.apple.quarantine voyage-doit 2>/dev/null || true
sudo mv voyage-doit /usr/local/bin/voyage-doit
```

#### Linux (`x86_64`)

```bash
curl -fsSL https://github.com/kolekonov/voyage.doit/releases/latest/download/voyage-doit-linux-x86_64.tar.gz | tar -xz
chmod +x voyage-doit
sudo mv voyage-doit /usr/local/bin/voyage-doit
```

> **Совет:** Чтобы установить без `sudo`, переместите бинарник в `~/.local/bin/` (убедитесь, что директория добавлена в `PATH`):
> ```bash
> mkdir -p ~/.local/bin && mv voyage-doit ~/.local/bin/
> ```

Запуск:

```bash
voyage-doit
```

---

## 🛠️ Build from Source / Сборка из исходников

### 🇬🇧 English

#### Prerequisites

- [Rust](https://rustup.rs/) (edition 2021) and Cargo

#### Install into `PATH` (`~/.cargo/bin`)

```bash
git clone https://github.com/kolekonov/voyage.doit.git
cd voyage.doit
cargo install --path .
voyage-doit
```

#### Or build a standalone release binary

```bash
git clone https://github.com/kolekonov/voyage.doit.git
cd voyage.doit
cargo build --release
./target/release/voyage-doit
```

> **Note on Google Calendar when building from source:**  
> Source builds do not include embedded OAuth keys unless you provide `VOYAGE_GCAL_CLIENT_ID` and `VOYAGE_GCAL_CLIENT_SECRET` at build time. Otherwise, configure your own Google OAuth2 `credentials.json` after installation:
> ```bash
> voyage-doit gcal setup --credentials /path/to/credentials.json
> ```

---

### 🇷🇺 Русский

#### Требования

- [Rust](https://rustup.rs/) (edition 2021) и Cargo

#### Установка в `PATH` (`~/.cargo/bin`)

```bash
git clone https://github.com/kolekonov/voyage.doit.git
cd voyage.doit
cargo install --path .
voyage-doit
```

#### Или сборка release-бинарника без установки

```bash
git clone https://github.com/kolekonov/voyage.doit.git
cd voyage.doit
cargo build --release
./target/release/voyage-doit
```

> **Примечание о Google Calendar при сборке из исходников:**  
> При локальной сборке OAuth-ключи не вшиваются в бинарник (если не заданы переменные окружения `VOYAGE_GCAL_CLIENT_ID` и `VOYAGE_GCAL_CLIENT_SECRET` на этапе компиляции). После установки укажите свой файл `credentials.json`:
> ```bash
> voyage-doit gcal setup --credentials /path/to/credentials.json
> ```

---

## 📅 Google Calendar Sync

If you installed a **GitHub Release**, sign in right away:

```bash
voyage-doit gcal login
```

If you built from source with your own OAuth2 client:

```bash
voyage-doit gcal setup --credentials /path/to/credentials.json
# Optionally specify calendar and target workspace:
voyage-doit gcal setup --calendar primary --workspace Work
```

### CLI Commands / CLI-команды

| Command | Description (EN) | Описание (RU) |
| --- | --- | --- |
| `voyage-doit gcal login` | Sign in using embedded OAuth keys | Авторизация со встроенными OAuth-ключами |
| `voyage-doit gcal setup` | Configure custom `credentials.json`, calendar, workspace | Настройка своего `credentials.json`, календаря и воркспейса |
| `voyage-doit gcal status` | Show auth status, calendar, target workspace, last sync | Статус авторизации, календарь, воркспейс и время синка |
| `voyage-doit gcal set-workspace <name>` | Set target workspace for calendar events | Выбрать воркспейс для событий календаря |
| `voyage-doit gcal sync` | Run a one-time sync | Выполнить разовую синхронизацию |
| `voyage-doit gcal resync` | Clear local GCal tasks, reset `sync_token`, and resync | Очистить локальные GCal-задачи и пересинхронизировать |
| `voyage-doit gcal enable` | Enable background sync in TUI | Включить фоновую синхронизацию в TUI |
| `voyage-doit gcal disable` | Pause background sync | Приостановить фоновую синхронизацию |
| `voyage-doit gcal logout` | Remove saved OAuth tokens | Удалить сохранённые OAuth-токены |

---

## 💾 Data Storage / Хранение данных

SQLite database (`tasks.db`) and Google Calendar config (`gcal.json`) are stored in your OS data directory (`dirs::data_dir()/voyage.doit`):

- **macOS:** `~/Library/Application Support/voyage.doit/`
- **Linux:** `~/.local/share/voyage.doit/`

---

## ⌨️ Keybindings / Управление в TUI

| Key | Action (EN) | Действие (RU) |
| --- | --- | --- |
| `Tab` | Switch between Workspaces and Tasks panels | Переключение между панелями Workspaces и Tasks |
| `j` / `k`, `↓` / `↑` | Move cursor down / up | Перемещение курсора вниз / вверх |
| `gg` / `G` | Jump to top / bottom | Переход в начало / конец списка |
| `h` / `l`, `←` / `→` | Collapse / expand subtasks or switch panel | Свернуть / развернуть подзадачи или сменить панель |
| `a` | Add task (or workspace in Workspaces panel) | Добавить задачу (или обычный воркспейс в Workspaces) |
| `A` | Add subtask (in Tasks) or Daily workspace (in Workspaces) | Добавить подзадачу (в Tasks) или Daily-воркспейс (в Workspaces) |
| `c` | Configure Daily workspace (in Workspaces panel) | Настроить Daily-воркспейс (в панели Workspaces) |
| `C` | Set target workspace for Google Calendar | Назначить целевой воркспейс для Google Calendar |
| `r` | Rename task or workspace | Переименовать задачу или воркспейс |
| `dd` / `u` | Delete item / Undo last action | Удалить элемент / Отменить последнее действие |
| `J` / `K` | Move item down / up | Переместить элемент вниз / вверх |
| `Space` | Toggle task completion | Отметить задачу выполненной / невыполненной |
| `Enter` | Open Markdown notes (`e` / `i` to edit) | Открыть Markdown-описание (`e` / `i` — редактировать) |
| `t` / `p` | Set due date / Cycle priority | Задать срок (`due_date`) / Переключить приоритет |
| `.` / `f` / `s` | Toggle completed / Filter / Sort | Показать/скрыть выполненные / Фильтр / Сортировка |
| `S` | Trigger manual Google Calendar sync | Запустить синхронизацию Google Calendar вручную |
| `/` / `?` / `Esc` | Search / Help / Clear filter or search | Поиск / Справка / Сброс фильтра или поиска |
| `q` / `Ctrl+c` | Quit | Выход |

---

## 🧪 Development / Разработка

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```
