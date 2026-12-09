# SPEC.md — Minimalist Local-First TUI Task Tracker (Dooit + Yazi Style)

## 1. Overview & Goals
Build a blazing-fast, minimalist terminal task tracker (TUI) in Rust for personal use.
- **Core UX References:** `dooit` (clean tree hierarchy, minimalist terminal aesthetic, workspaces + nested subtasks) and `yazi` (modal Vim-like navigation, instant creation/deletion/undo, hidden-item toggle).
- **Performance:** Instant startup (<15ms) and sub-millisecond operations via single static Rust binary + embedded SQLite (`WAL` mode).
- **Keyboard-First & Layout-Independent:** Full Vim/Yazi navigation working identically on both **English (EN)** and **Russian (RU)** keyboard layouts in any terminal emulator without requiring Kitty Keyboard Protocol.
- **Future-Ready Storage:** SQLite schema and soft-delete mutation rules designed from day one to support background synchronization with **Google Calendar** in Phase 2.

---

## 2. Tech Stack & Dependencies
- **Language:** Rust (edition 2021)
- **TUI & Terminal:**
  - `ratatui` (latest stable, e.g., `0.29`)
  - `crossterm` (latest stable, e.g., `0.28`)
- **Storage & Utilities:**
  - `rusqlite` with `features = ["bundled"]` (embeds SQLite C source; zero system dependencies)
  - `uuid` with `features = ["v4"]`
  - `chrono` with `features = ["serde"]` (UTC ISO-8601 timestamps and local date parsing)
  - `dirs` (resolve platform data directory: `~/.local/share/tasktui/tasks.db` on Linux/macOS, `%APPDATA%\tasktui\tasks.db` on Windows)
  - `anyhow` (error handling)

---

## 3. SQLite Database Schema (Google Calendar Ready)
Initialize SQLite on startup with:
```sql
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
```

### Tables
```sql
CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY,              -- UUID v4
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    created_at TEXT NOT NULL,         -- UTC ISO-8601
    updated_at TEXT NOT NULL,         -- UTC ISO-8601
    deleted_at TEXT                   -- Nullable UTC ISO-8601 (soft delete)
);

CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,              -- UUID v4
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    parent_id TEXT REFERENCES tasks(id), -- NULL for root tasks, UUID for nested subtasks
    title TEXT NOT NULL,
    notes TEXT,
    is_completed INTEGER NOT NULL DEFAULT 0, -- 0 or 1
    priority INTEGER NOT NULL DEFAULT 0,     -- 0: none, 1: low, 2: medium, 3: high
    position INTEGER NOT NULL,               -- Ordering index among siblings
    due_date TEXT,                           -- YYYY-MM-DD (nullable)
    due_time TEXT,                           -- HH:MM 24h format (nullable; NULL = all-day event)
    duration_minutes INTEGER DEFAULT 60,     -- Default event length for timed GCal events
    is_collapsed INTEGER NOT NULL DEFAULT 0, -- UI tree collapse state (0 or 1)
    gcal_event_id TEXT,                      -- Reserved for Google Calendar Event ID
    created_at TEXT NOT NULL,                -- UTC ISO-8601
    updated_at TEXT NOT NULL,                -- UTC ISO-8601 (updated on EVERY change)
    last_synced_at TEXT,                     -- Reserved: last successful GCal sync timestamp
    deleted_at TEXT                          -- Nullable UTC ISO-8601 (soft delete for GCal sync)
);

CREATE INDEX IF NOT EXISTS idx_tasks_workspace ON tasks(workspace_id, deleted_at, position);
CREATE INDEX IF NOT EXISTS idx_tasks_parent ON tasks(parent_id, deleted_at, position);
CREATE INDEX IF NOT EXISTS idx_tasks_due ON tasks(due_date, deleted_at);
```

### Storage & Mutation Rules
1. **Default Seed:** If `workspaces` has zero active rows on startup, insert default workspace `"Inbox"` (`position = 0`).
2. **Always Bump `updated_at`:** Every edit to `title`, `due_date`, `due_time`, `is_completed`, `priority`, or `deleted_at` must set `updated_at = Utc::now().to_rfc3339()`.
3. **Soft Delete Only:** Deleting a task (and its recursive descendants) or workspace sets `deleted_at` instead of running `DELETE FROM` so future Google Calendar sync can read `gcal_event_id` and delete remote calendar events. UI queries always filter `WHERE deleted_at IS NULL`.
4. **Startup Cleanup:** On startup, purge rows where `deleted_at IS NOT NULL AND gcal_event_id IS NULL`.

---

## 4. RU/EN Layout-Independent Input Handling
Standard terminals send `KeyCode::Char('ф')` instead of `KeyCode::Char('a')` when the Russian keyboard layout is active.
- In **`Normal`** and **`Help`** modes, pass `KeyCode::Char(c)` through a deterministic `normalize_ru_char(c: char) -> char` mapper before dispatching commands:
  - Lowercase ЙЦУКЕН → QWERTY:
    `'й'=>'q'`, `'ц'=>'w'`, `'у'=>'e'`, `'к'=>'r'`, `'е'=>'t'`, `'н'=>'y'`, `'г'=>'u'`, `'ш'=>'i'`, `'щ'=>'o'`, `'з'=>'p'`, `'ф'=>'a'`, `'ы'=>'s'`, `'в'=>'d'`, `'а'=>'f'`, `'п'=>'g'`, `'р'=>'h'`, `'о'=>'j'`, `'л'=>'k'`, `'д'=>'l'`, `'я'=>'z'`, `'ч'=>'x'`, `'с'=>'c'`, `'м'=>'v'`, `'и'=>'b'`, `'т'=>'n'`, `'ь'=>'m'`
  - Uppercase ЙЦУКЕН → QWERTY:
    `'Й'=>'Q'`, `'Ц'=>'W'`, `'У'=>'E'`, `'К'=>'R'`, `'Е'=>'T'`, `'Н'=>'Y'`, `'Г'=>'U'`, `'Ш'=>'I'`, `'Щ'=>'O'`, `'З'=>'P'`, `'Ф'=>'A'`, `'Ы'=>'S'`, `'В'=>'D'`, `'А'=>'F'`, `'П'=>'G'`, `'Р'=>'H'`, `'О'=>'J'`, `'Л'=>'K'`, `'Д'=>'L'`, `'Я'=>'Z'`, `'Ч'=>'X'`, `'С'=>'C'`, `'М'=>'V'`, `'И'=>'B'`, `'Т'=>'N'`, `'Ь'=>'M'`
  - Punctuation keys:
    `'ю'=>'.'`, `'.'=>'/'`, `','=>'?'` (note: handle `'.'` carefully—map `'.'` to toggle completed, and `'/'` or `KeyCode::Char('.')` only if desired; specifically: keep `'.'` as toggle-completed on EN, map `'ю' => '.'` so RU `.` toggles completed, and map `'/' => Search` on EN while `'?'` opens Help).
- In **text-input modes** (`InlineInput`, `DateInput`, `Search`), bypass `normalize_ru_char` completely and accept raw UTF-8 characters (`char`) directly into the input buffer (supporting full Unicode cursor movement, Backspace, Delete, Left/Right arrows).

---

## 5. Application Modes & Keybindings

### 5.1 Modes
1. **`Normal`**: Default navigation and command mode.
2. **`InlineInput`**: Active inline text editor rendered directly in the workspace list or task tree (for adding sibling task, adding child subtask, creating workspace, or renaming).
3. **`DateInput`**: Compact inline/footer input for setting `due_date` and `due_time` on the selected task.
4. **`Search`**: Live incremental filter input in the bottom bar (case-insensitive substring match).
5. **`Help`**: Centered modal popup showing keybindings.

### 5.2 Keybindings (`Normal` Mode)
| Key (Normalized) | Action |
| :--- | :--- |
| `j` / `Down` | Move cursor down in active pane |
| `k` / `Up` | Move cursor up in active pane |
| `gg` (double-tap `g`) | Jump to first item in active pane |
| `G` (`Shift+g`) | Jump to last item in active pane |
| `h` / `Left` | **Tasks pane:** collapse expanded task; if already collapsed or leaf, move cursor to parent task; if root task, focus Workspaces pane. |
| `l` / `Right` | **Workspaces pane:** focus Tasks pane. **Tasks pane:** expand collapsed task; if already expanded with children, move cursor to first child. |
| `Tab` | Switch focus between Workspaces pane and Tasks pane |
| `Space` | Toggle `is_completed` on selected task |
| `a` | **Workspaces pane:** add new workspace inline. **Tasks pane:** insert new sibling task right below selected task inline. |
| `A` (`Shift+a`) | **Tasks pane:** expand selected task (if collapsed) and add a nested child subtask inline. |
| `r` | Rename selected workspace or task inline |
| `d` | Soft-delete selected task (with subtree) or workspace immediately, push command to Undo stack, show status message `"Deleted (u to undo)"` |
| `u` | Undo last action from in-memory Undo stack (max 50 steps: delete, toggle complete, rename, reorder, date/priority edit) |
| `J` (`Shift+j`) | Move selected task/workspace down among siblings (swaps `position`) |
| `K` (`Shift+k`) | Move selected task/workspace up among siblings (swaps `position`) |
| `t` | Open `DateInput` for selected task |
| `p` | Cycle task priority (`0 → 1 → 2 → 3 → 0`) |
| `.` (or RU `ю`) | Toggle visibility of completed tasks (like hidden files in Yazi; default: visible) |
| `f` | Cycle filter mode: `All` → `Today & Overdue` → `Scheduled` |
| `s` | Cycle sort mode: `Manual` → `Due Date` → `Priority` |
| `/` | Enter `Search` mode |
| `?` | Toggle `Help` modal |
| `Esc` | Clear active search query or reset filter to `All` if active |
| `q` / `Ctrl+c` | Cleanly restore terminal and quit |

### 5.3 Keybindings (`InlineInput`, `DateInput`, `Search`)
- `Enter`: Commit input (if empty on creation, cancel cleanly; if empty in `DateInput`, clear `due_date` and `due_time`).
- `Esc`: Cancel and return to `Normal` mode without modifying data.
- `Left` / `Right` / `Home` / `End` / `Backspace` / `Delete`: Standard UTF-8 character-safe cursor editing.

---

## 6. Smart Date & Time Parser (`DateInput`)
When pressing `t`, open input prefilled with the task's current `due_date` (and `due_time` if set). Parse on `Enter`:
- `""` (empty) → clears `due_date = None`, `due_time = None`
- `tod` or `today` → local today (`YYYY-MM-DD`), `due_time = None`
- `tom` or `tomorrow` → local tomorrow (`YYYY-MM-DD`), `due_time = None`
- `+{N}d` (e.g., `+3d`, `+14d`) → local today + N days
- `YYYY-MM-DD` (e.g., `2026-12-15`) → date only (all-day event)
- `YYYY-MM-DD HH:MM` (e.g., `2026-12-15 14:30`) → date + time
- `HH:MM` (e.g., `18:00`) → preserves existing `due_date` (or defaults to today if none) and sets `due_time`
- Invalid format → show brief error message in status bar (`"Invalid date format"`) without crashing.

---

## 7. TUI Layout & Visual Design (`ratatui`)
- **Terminal Lifecycle:** Enter alternate screen + raw mode on start; install a `std::panic::set_hook` that restores terminal state before printing panic output so the user's shell is never left corrupted.
- **Color Palette (Tokyo Night / Catppuccin Dark):**
  - Focused pane border: Cyan / Blue (`Color::Rgb(122, 162, 247)`)
  - Unfocused pane border: Dark Gray (`Color::DarkGray`)
  - Selected row highlight: Subtle dark background (`Color::Rgb(41, 46, 66)`) + bold text
  - Completed tasks: `Modifier::CROSSED_OUT` + `Color::DarkGray`
  - Overdue due-date badge: `Color::Red`; Today badge: `Color::Green`; Future badge: `Color::Yellow`
- **Screen Layout:**
  - **Main Area (`Min(3)`):** Horizontal 2-pane split:
    - **Left Pane (`24%` width) — `Workspaces`:** Lists workspaces with active (incomplete) task count right-aligned (`Inbox    4`).
    - **Right Pane (`76%` width) — `Tasks`:**
      - Title bar shows active workspace name on left and active `[Filter: ...] [Sort: ...]` badges on right.
      - Hierarchical tree rendering:
        - Indentation (`2 spaces` per depth level) + collapse indicator (`▾ ` / `▸ ` if task has children, `  ` if leaf).
        - Checkbox (`[ ]` / `[x]`), priority marker (`!`, `!!`, `!!!`), task title, and right-aligned due date/time (`2026-12-15 14:30`).
        - When `InlineInput` is active for adding/renaming, render an inline cursor (`▏`) directly at that row in the tree/workspace list.
      - **Flat View Fallback:** When `Sort != Manual` or `Filter != All` or `Search` is non-empty, flatten matching tasks and prefix title with a dim parent breadcrumb (`Parent › `) so matching subtasks remain visible even if their parent was collapsed.
  - **Bottom Status Bar (`Length(1)`):**
    - Left: Colored mode pill (` NORMAL `, ` INSERT `, ` DATE `, ` SEARCH `).
    - Center: Full breadcrumb of selected task (`Workspace / Parent / Task`) or transient status toast (`Deleted (u to undo)`).
    - Right: Completion counter (`3/12 done`) + `? help`.

---

## 8. Implementation Milestones (Execute Sequentially)
1. **Milestone 1 — Project Setup & SQLite Layer:**
   - Initialize Cargo project with `ratatui`, `crossterm`, `rusqlite` (`bundled`), `uuid`, `chrono`, `dirs`, `anyhow`.
   - Implement DB initialization (`WAL` mode, schema creation, `"Inbox"` seed, startup purge) and repository methods for workspaces & tasks (CRUD, recursive subtree soft-delete, restore, sibling reordering).
   - Verify with `cargo check` and unit tests for tree operations & soft deletes.
2. **Milestone 2 — TUI Skeleton & Tree Rendering:**
   - Implement terminal setup/teardown + panic hook, 2-pane layout (`Workspaces` + `Task Tree`), bottom status bar, and recursive tree flattening for display.
3. **Milestone 3 — RU/EN Key Handler, Modes & Undo Stack:**
   - Implement `normalize_ru_char`, `gg` double-tap state, `Normal` / `InlineInput` / `Search` / `Help` modes, inline creation (`a`, `A`) and renaming (`r`), `J`/`K` reordering, and the 50-step Undo stack (`u`).
4. **Milestone 4 — Smart Date Input, Filters & Sorting:**
   - Implement `DateInput` (`t`) parser + unit tests, `.` completed visibility toggle, `f` filter cycling, `s` sort cycling, and `/` live search.
   - Verify clean release build with `cargo build --release`.

---

## 9. Phase 2 Contract (Do Not Implement Yet, Preserve Schema)
In Phase 2, a background thread/worker will query `tasks WHERE due_date IS NOT NULL AND (last_synced_at IS NULL OR updated_at > last_synced_at)` and sync with Google Calendar:
- `due_date` + `due_time IS NULL` → GCal All-Day Event (`start.date`).
- `due_date` + `due_time IS NOT NULL` → GCal Timed Event (`start.dateTime` + `duration_minutes`).
- `deleted_at IS NOT NULL AND gcal_event_id IS NOT NULL` → GCal `events.delete`, followed by physical SQLite `DELETE`.
**Constraint:** Do not remove or repurpose `gcal_event_id`, `updated_at`, `last_synced_at`, or `deleted_at`.
