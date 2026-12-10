use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row};
use uuid::Uuid;

use crate::models::{DailyConfig, NewTask, Priority, Task, Workspace, WorkspaceKind};

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL DEFAULT 'regular',
    config_json TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS app_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    parent_id TEXT REFERENCES tasks(id),
    title TEXT NOT NULL,
    notes TEXT,
    is_completed INTEGER NOT NULL DEFAULT 0,
    priority INTEGER NOT NULL DEFAULT 0,
    position INTEGER NOT NULL,
    due_date TEXT,
    due_time TEXT,
    duration_minutes INTEGER DEFAULT 60,
    is_collapsed INTEGER NOT NULL DEFAULT 0,
    gcal_event_id TEXT,
    gcal_recurring_event_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    last_synced_at TEXT,
    deleted_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_tasks_workspace ON tasks(workspace_id, deleted_at, position);
CREATE INDEX IF NOT EXISTS idx_tasks_parent ON tasks(parent_id, deleted_at, position);
CREATE INDEX IF NOT EXISTS idx_tasks_due ON tasks(due_date, deleted_at);
"#;

const TASK_COLUMNS: &str = "id, workspace_id, parent_id, title, notes, is_completed, priority, \
    position, due_date, due_time, duration_minutes, is_collapsed, gcal_event_id, \
    gcal_recurring_event_id, created_at, updated_at, last_synced_at, deleted_at";

pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens or creates the SQLite database at `path` and initializes schema/seed data.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create db directory {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open sqlite db {}", path.display()))?;
        let db = Self { conn };
        db.configure_and_init()?;
        Ok(db)
    }

    /// Opens an in-memory SQLite database (used for unit tests).
    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().context("failed to open in-memory sqlite db")?;
        let db = Self { conn };
        db.configure_and_init()?;
        Ok(db)
    }

    pub fn default_db_path() -> Result<PathBuf> {
        let base = dirs::data_dir().context("could not resolve platform data directory")?;
        let new_path = base.join("voyage.doit").join("tasks.db");
        let legacy_path = base.join("tasktui").join("tasks.db");
        if !new_path.exists() && legacy_path.exists() {
            if let Some(parent) = new_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&legacy_path, &new_path)?;
        }
        Ok(new_path)
    }

    fn configure_and_init(&self) -> Result<()> {
        self.conn
            .execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;",
            )
            .context("failed to set SQLite pragmas")?;
        self.init_schema_and_seed()?;
        self.purge_orphaned_soft_deletes()?;
        Ok(())
    }

    pub fn init_schema_and_seed(&self) -> Result<()> {
        self.conn
            .execute_batch(SCHEMA_SQL)
            .context("failed to create SQLite schema")?;
        self.ensure_workspaces_columns()?;
        self.ensure_tasks_columns()?;

        let active_regular_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM workspaces WHERE deleted_at IS NULL AND kind = 'regular'",
            [],
            |row| row.get(0),
        )?;

        if active_regular_count == 0 {
            self.create_workspace("Inbox", 0)?;
        }

        let daily_seeded: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM app_meta WHERE key = 'daily_seeded'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if daily_seeded.is_none() {
            let max_pos: i64 = self.conn.query_row(
                "SELECT COALESCE(MAX(position), -1) FROM workspaces WHERE deleted_at IS NULL",
                [],
                |row| row.get(0),
            )?;
            self.create_workspace_with_kind(
                "Daily",
                max_pos + 1,
                WorkspaceKind::Daily,
                Some(&DailyConfig::default()),
            )?;
            self.conn.execute(
                "INSERT INTO app_meta (key, value) VALUES ('daily_seeded', '1')",
                [],
            )?;
        }
        Ok(())
    }

    fn ensure_workspaces_columns(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(workspaces)")?;
        let mut has_kind = false;
        let mut has_config_json = false;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for col in rows {
            match col?.as_str() {
                "kind" => has_kind = true,
                "config_json" => has_config_json = true,
                _ => {}
            }
        }
        if !has_kind {
            self.conn
                .execute(
                    "ALTER TABLE workspaces ADD COLUMN kind TEXT NOT NULL DEFAULT 'regular'",
                    [],
                )
                .context("failed to add workspaces.kind column")?;
        }
        if !has_config_json {
            self.conn
                .execute("ALTER TABLE workspaces ADD COLUMN config_json TEXT", [])
                .context("failed to add workspaces.config_json column")?;
        }
        Ok(())
    }

    fn ensure_tasks_columns(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(tasks)")?;
        let mut has_recurring = false;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for col in rows {
            if col? == "gcal_recurring_event_id" {
                has_recurring = true;
                break;
            }
        }
        if !has_recurring {
            self.conn
                .execute(
                    "ALTER TABLE tasks ADD COLUMN gcal_recurring_event_id TEXT",
                    [],
                )
                .context("failed to add gcal_recurring_event_id column")?;
        }
        self.conn
            .execute(
                "CREATE INDEX IF NOT EXISTS idx_tasks_gcal_recurring \
                 ON tasks(gcal_recurring_event_id, deleted_at)",
                [],
            )
            .context("failed to create idx_tasks_gcal_recurring")?;
        Ok(())
    }

    /// Purges soft-deleted rows that have no remote Google Calendar event to delete.
    pub fn purge_orphaned_soft_deletes(&self) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM tasks WHERE deleted_at IS NOT NULL AND gcal_event_id IS NULL",
            [],
        )?;
        // Only purge soft-deleted workspaces once all their tasks (including synced ones) are gone.
        tx.execute(
            "DELETE FROM workspaces WHERE deleted_at IS NOT NULL \
             AND NOT EXISTS (SELECT 1 FROM tasks WHERE tasks.workspace_id = workspaces.id)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_workspaces(&self) -> Result<Vec<Workspace>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, position, kind, config_json, created_at, updated_at, deleted_at \
             FROM workspaces WHERE deleted_at IS NULL \
             ORDER BY position ASC, created_at ASC",
        )?;
        let rows = stmt.query_map([], row_to_workspace)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn create_workspace(&self, name: &str, position: i64) -> Result<Workspace> {
        self.create_workspace_with_kind(name, position, WorkspaceKind::Regular, None)
    }

    pub fn create_workspace_with_kind(
        &self,
        name: &str,
        position: i64,
        kind: WorkspaceKind,
        config: Option<&DailyConfig>,
    ) -> Result<Workspace> {
        let id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        let effective_config = match (kind, config) {
            (WorkspaceKind::Daily, Some(cfg)) => Some(cfg.clone()),
            (WorkspaceKind::Daily, None) => Some(DailyConfig::default()),
            (WorkspaceKind::Regular, _) => None,
        };
        let config_json = effective_config
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .context("failed to serialize daily workspace config")?;

        self.conn.execute(
            "INSERT INTO workspaces (id, name, position, kind, config_json, created_at, updated_at, deleted_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, NULL)",
            params![id, name, position, kind.as_str(), config_json, now],
        )?;
        Ok(Workspace {
            id,
            name: name.to_string(),
            position,
            kind,
            config: effective_config,
            created_at: now.clone(),
            updated_at: now,
            deleted_at: None,
        })
    }

    pub fn update_workspace_config(&self, id: &str, config: &DailyConfig) -> Result<()> {
        let now = now_rfc3339();
        let config_json =
            serde_json::to_string(config).context("failed to serialize daily workspace config")?;
        self.conn.execute(
            "UPDATE workspaces SET config_json = ?1, updated_at = ?2 WHERE id = ?3",
            params![config_json, now, id],
        )?;
        Ok(())
    }

    pub fn rename_workspace(&self, id: &str, name: &str) -> Result<()> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE workspaces SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![name, now, id],
        )?;
        Ok(())
    }

    pub fn soft_delete_workspace(&self, id: &str) -> Result<()> {
        let now = now_rfc3339();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE tasks SET deleted_at = ?1, updated_at = ?1 \
             WHERE workspace_id = ?2 AND deleted_at IS NULL",
            params![now, id],
        )?;
        tx.execute(
            "UPDATE workspaces SET deleted_at = ?1, updated_at = ?1 \
             WHERE id = ?2 AND deleted_at IS NULL",
            params![now, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn restore_workspace(&self, id: &str) -> Result<()> {
        let deleted_at: Option<String> = self
            .conn
            .query_row(
                "SELECT deleted_at FROM workspaces WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();

        let Some(ts) = deleted_at else {
            return Ok(());
        };

        let now = now_rfc3339();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE workspaces SET deleted_at = NULL, updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        tx.execute(
            "UPDATE tasks SET deleted_at = NULL, updated_at = ?1 \
             WHERE workspace_id = ?2 AND deleted_at = ?3",
            params![now, id, ts],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn swap_workspace_positions(&self, id_a: &str, id_b: &str) -> Result<()> {
        swap_positions_in_table(&self.conn, "workspaces", id_a, id_b)
    }

    pub fn list_tasks_by_workspace(&self, workspace_id: &str) -> Result<Vec<Task>> {
        let sql = format!(
            "SELECT {TASK_COLUMNS} FROM tasks \
             WHERE workspace_id = ?1 AND deleted_at IS NULL \
             ORDER BY position ASC, created_at ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![workspace_id], row_to_task)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_all_active_tasks(&self) -> Result<Vec<Task>> {
        let sql = format!(
            "SELECT {TASK_COLUMNS} FROM tasks \
             WHERE deleted_at IS NULL \
             ORDER BY position ASC, created_at ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], row_to_task)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn create_task(&self, new_task: &NewTask) -> Result<Task> {
        let id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO tasks (
                id, workspace_id, parent_id, title, notes, is_completed, priority,
                position, due_date, due_time, duration_minutes, is_collapsed,
                gcal_event_id, created_at, updated_at, last_synced_at, deleted_at
            ) VALUES (
                ?1, ?2, ?3, ?4, NULL, 0, 0,
                ?5, NULL, NULL, 60, 0,
                NULL, ?6, ?6, NULL, NULL
            )",
            params![
                id,
                new_task.workspace_id,
                new_task.parent_id,
                new_task.title,
                new_task.position,
                now
            ],
        )?;
        Ok(Task {
            id,
            workspace_id: new_task.workspace_id.clone(),
            parent_id: new_task.parent_id.clone(),
            title: new_task.title.clone(),
            notes: None,
            is_completed: false,
            priority: Priority::None,
            position: new_task.position,
            due_date: None,
            due_time: None,
            duration_minutes: 60,
            is_collapsed: false,
            gcal_event_id: None,
            gcal_recurring_event_id: None,
            created_at: now.clone(),
            updated_at: now,
            last_synced_at: None,
            deleted_at: None,
        })
    }

    pub fn rename_task(&self, id: &str, title: &str) -> Result<()> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE tasks SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title, now, id],
        )?;
        Ok(())
    }

    pub fn set_task_completed(&self, id: &str, is_completed: bool) -> Result<()> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE tasks SET is_completed = ?1, updated_at = ?2 WHERE id = ?3",
            params![i32::from(is_completed), now, id],
        )?;
        Ok(())
    }

    pub fn set_task_priority(&self, id: &str, priority: Priority) -> Result<()> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE tasks SET priority = ?1, updated_at = ?2 WHERE id = ?3",
            params![priority.as_i32(), now, id],
        )?;
        Ok(())
    }

    pub fn set_task_due(
        &self,
        id: &str,
        due_date: Option<&str>,
        due_time: Option<&str>,
    ) -> Result<()> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE tasks SET due_date = ?1, due_time = ?2, updated_at = ?3 WHERE id = ?4",
            params![due_date, due_time, now, id],
        )?;
        Ok(())
    }

    /// Updates a task's markdown description, normalizing whitespace-only text to `None`.
    pub fn set_task_notes(&self, id: &str, notes: Option<&str>) -> Result<()> {
        let now = now_rfc3339();
        let normalized = notes.filter(|s| !s.trim().is_empty());
        self.conn.execute(
            "UPDATE tasks SET notes = ?1, updated_at = ?2 WHERE id = ?3",
            params![normalized, now, id],
        )?;
        Ok(())
    }

    pub fn set_task_collapsed(&self, id: &str, is_collapsed: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE tasks SET is_collapsed = ?1 WHERE id = ?2",
            params![i32::from(is_collapsed), id],
        )?;
        Ok(())
    }

    pub fn shift_sibling_positions_from(
        &self,
        workspace_id: &str,
        parent_id: Option<&str>,
        from_pos: i64,
    ) -> Result<()> {
        match parent_id {
            Some(pid) => {
                self.conn.execute(
                    "UPDATE tasks SET position = position + 1 \
                     WHERE workspace_id = ?1 AND parent_id = ?2 \
                     AND deleted_at IS NULL AND position >= ?3",
                    params![workspace_id, pid, from_pos],
                )?;
            }
            None => {
                self.conn.execute(
                    "UPDATE tasks SET position = position + 1 \
                     WHERE workspace_id = ?1 AND parent_id IS NULL \
                     AND deleted_at IS NULL AND position >= ?2",
                    params![workspace_id, from_pos],
                )?;
            }
        }
        Ok(())
    }

    /// Soft-deletes `id` and all its active descendants using a shared timestamp.
    pub fn soft_delete_task_subtree(&self, id: &str) -> Result<()> {
        let now = now_rfc3339();
        self.conn.execute(
            "WITH RECURSIVE subtree(id) AS (
                SELECT ?1
                UNION ALL
                SELECT t.id FROM tasks t
                JOIN subtree s ON t.parent_id = s.id
            )
            UPDATE tasks SET deleted_at = ?2, updated_at = ?2
            WHERE id IN (SELECT id FROM subtree) AND deleted_at IS NULL",
            params![id, now],
        )?;
        Ok(())
    }

    /// Restores `id` and descendants that were soft-deleted in the same batch.
    pub fn restore_task_subtree(&self, id: &str) -> Result<()> {
        let deleted_at: Option<String> = self
            .conn
            .query_row(
                "SELECT deleted_at FROM tasks WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();

        let Some(ts) = deleted_at else {
            return Ok(());
        };

        let now = now_rfc3339();
        self.conn.execute(
            "WITH RECURSIVE subtree(id) AS (
                SELECT ?1
                UNION ALL
                SELECT t.id FROM tasks t
                JOIN subtree s ON t.parent_id = s.id
            )
            UPDATE tasks SET deleted_at = NULL, updated_at = ?2
            WHERE id IN (SELECT id FROM subtree) AND deleted_at = ?3",
            params![id, now, ts],
        )?;
        Ok(())
    }

    pub fn swap_task_positions(&self, id_a: &str, id_b: &str) -> Result<()> {
        swap_positions_in_table(&self.conn, "tasks", id_a, id_b)
    }

    pub fn list_tasks_pending_gcal_delete(&self) -> Result<Vec<Task>> {
        let sql = format!(
            "SELECT {TASK_COLUMNS} FROM tasks \
             WHERE gcal_event_id IS NOT NULL AND (deleted_at IS NOT NULL OR due_date IS NULL)"
        );
        self.query_tasks(&sql)
    }

    pub fn list_tasks_pending_gcal_push(&self) -> Result<Vec<Task>> {
        let sql = format!(
            "SELECT {TASK_COLUMNS} FROM tasks \
             WHERE deleted_at IS NULL AND due_date IS NOT NULL \
             AND (last_synced_at IS NULL OR updated_at > last_synced_at) \
             ORDER BY created_at ASC"
        );
        self.query_tasks(&sql)
    }

    pub fn find_task_by_gcal_event_id(&self, event_id: &str) -> Result<Option<Task>> {
        let sql = format!(
            "SELECT {TASK_COLUMNS} FROM tasks \
             WHERE gcal_event_id = ?1 AND deleted_at IS NULL LIMIT 1"
        );
        self.conn
            .query_row(&sql, params![event_id], row_to_task)
            .optional()
            .map_err(Into::into)
    }

    pub fn find_active_task_by_gcal_recurring_id(
        &self,
        recurring_id: &str,
    ) -> Result<Option<Task>> {
        let sql = format!(
            "SELECT {TASK_COLUMNS} FROM tasks \
             WHERE gcal_recurring_event_id = ?1 AND is_completed = 0 AND deleted_at IS NULL \
             LIMIT 1"
        );
        self.conn
            .query_row(&sql, params![recurring_id], row_to_task)
            .optional()
            .map_err(Into::into)
    }

    pub fn list_completed_recurring_ids_without_active(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT t.gcal_recurring_event_id \
             FROM tasks t \
             WHERE t.gcal_recurring_event_id IS NOT NULL \
               AND t.is_completed = 1 \
               AND t.deleted_at IS NULL \
               AND NOT EXISTS ( \
                   SELECT 1 FROM tasks a \
                   WHERE a.gcal_recurring_event_id = t.gcal_recurring_event_id \
                     AND a.is_completed = 0 \
                     AND a.deleted_at IS NULL \
               )",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn clear_synced_gcal_tasks(&self) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE tasks SET parent_id = NULL \
             WHERE parent_id IN (SELECT id FROM tasks WHERE gcal_event_id IS NOT NULL)",
            [],
        )?;
        let count = tx.execute("DELETE FROM tasks WHERE gcal_event_id IS NOT NULL", [])?;
        tx.commit()?;
        Ok(count)
    }

    pub fn mark_task_gcal_synced(
        &self,
        id: &str,
        gcal_event_id: &str,
        synced_at: &str,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE tasks SET gcal_event_id = ?1, last_synced_at = ?2 WHERE id = ?3",
            params![gcal_event_id, synced_at, id],
        )?;
        Ok(())
    }

    pub fn clear_task_gcal_link(&self, id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE tasks SET gcal_event_id = NULL, last_synced_at = NULL WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn hard_delete_task(&self, id: &str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE tasks SET parent_id = NULL WHERE parent_id = ?1",
            params![id],
        )?;
        tx.execute("DELETE FROM tasks WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_task_from_gcal(
        &self,
        workspace_id: &str,
        title: &str,
        notes: Option<&str>,
        due_date: Option<&str>,
        due_time: Option<&str>,
        duration_minutes: i64,
        gcal_event_id: &str,
        gcal_recurring_event_id: Option<&str>,
        updated_at: &str,
        synced_at: &str,
    ) -> Result<Task> {
        let id = Uuid::new_v4().to_string();
        let next_pos: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM tasks \
             WHERE workspace_id = ?1 AND parent_id IS NULL AND deleted_at IS NULL",
            params![workspace_id],
            |r| r.get(0),
        )?;
        let normalized_notes = notes.filter(|s| !s.trim().is_empty());
        self.conn.execute(
            "INSERT INTO tasks (
                id, workspace_id, parent_id, title, notes, is_completed, priority,
                position, due_date, due_time, duration_minutes, is_collapsed,
                gcal_event_id, gcal_recurring_event_id, created_at, updated_at, last_synced_at, deleted_at
             ) VALUES (?1, ?2, NULL, ?3, ?4, 0, 0, ?5, ?6, ?7, ?8, 0, ?9, ?10, ?11, ?11, ?12, NULL)",
            params![
                id,
                workspace_id,
                title,
                normalized_notes,
                next_pos,
                due_date,
                due_time,
                duration_minutes,
                gcal_event_id,
                gcal_recurring_event_id,
                updated_at,
                synced_at,
            ],
        )?;
        let sql = format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = ?1");
        self.conn
            .query_row(&sql, params![id], row_to_task)
            .map_err(Into::into)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_task_from_gcal(
        &self,
        id: &str,
        title: &str,
        notes: Option<&str>,
        due_date: Option<&str>,
        due_time: Option<&str>,
        duration_minutes: i64,
        gcal_recurring_event_id: Option<&str>,
        updated_at: &str,
        synced_at: &str,
    ) -> Result<()> {
        let normalized_notes = notes.filter(|s| !s.trim().is_empty());
        self.conn.execute(
            "UPDATE tasks SET title = ?1, notes = ?2, due_date = ?3, due_time = ?4, \
             duration_minutes = ?5, gcal_recurring_event_id = ?6, updated_at = ?7, last_synced_at = ?8 WHERE id = ?9",
            params![
                title,
                normalized_notes,
                due_date,
                due_time,
                duration_minutes,
                gcal_recurring_event_id,
                updated_at,
                synced_at,
                id,
            ],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn switch_task_gcal_event(
        &self,
        id: &str,
        new_gcal_event_id: &str,
        title: &str,
        notes: Option<&str>,
        due_date: Option<&str>,
        due_time: Option<&str>,
        duration_minutes: i64,
        gcal_recurring_event_id: Option<&str>,
        updated_at: &str,
        synced_at: &str,
    ) -> Result<()> {
        let normalized_notes = notes.filter(|s| !s.trim().is_empty());
        self.conn.execute(
            "UPDATE tasks SET gcal_event_id = ?1, title = ?2, notes = ?3, due_date = ?4, due_time = ?5, \
             duration_minutes = ?6, gcal_recurring_event_id = ?7, updated_at = ?8, last_synced_at = ?9 WHERE id = ?10",
            params![
                new_gcal_event_id,
                title,
                normalized_notes,
                due_date,
                due_time,
                duration_minutes,
                gcal_recurring_event_id,
                updated_at,
                synced_at,
                id,
            ],
        )?;
        Ok(())
    }

    pub fn soft_delete_and_unlink_gcal_task(&self, id: &str) -> Result<()> {
        self.soft_delete_task_subtree(id)?;
        self.clear_task_gcal_link(id)?;
        Ok(())
    }

    fn query_tasks(&self, sql: &str) -> Result<Vec<Task>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], row_to_task)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339()
}

fn swap_positions_in_table(conn: &Connection, table: &str, id_a: &str, id_b: &str) -> Result<()> {
    let select_sql = format!("SELECT position FROM {table} WHERE id = ?1");
    let update_sql = format!("UPDATE {table} SET position = ?1, updated_at = ?2 WHERE id = ?3");

    let tx = conn.unchecked_transaction()?;
    let pos_a: i64 = tx.query_row(&select_sql, params![id_a], |r| r.get(0))?;
    let pos_b: i64 = tx.query_row(&select_sql, params![id_b], |r| r.get(0))?;
    let now = now_rfc3339();
    tx.execute(&update_sql, params![pos_b, now, id_a])?;
    tx.execute(&update_sql, params![pos_a, now, id_b])?;
    tx.commit()?;
    Ok(())
}

fn row_to_workspace(row: &Row<'_>) -> rusqlite::Result<Workspace> {
    let kind_raw: String = row.get(3)?;
    let kind = WorkspaceKind::from_str(&kind_raw);
    let config_raw: Option<String> = row.get(4)?;
    let config = match kind {
        WorkspaceKind::Daily => Some(
            config_raw
                .as_deref()
                .and_then(|s| serde_json::from_str::<DailyConfig>(s).ok())
                .unwrap_or_default(),
        ),
        WorkspaceKind::Regular => None,
    };
    Ok(Workspace {
        id: row.get(0)?,
        name: row.get(1)?,
        position: row.get(2)?,
        kind,
        config,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        deleted_at: row.get(7)?,
    })
}

fn row_to_task(row: &Row<'_>) -> rusqlite::Result<Task> {
    Ok(Task {
        id: row.get(0)?,
        workspace_id: row.get(1)?,
        parent_id: row.get(2)?,
        title: row.get(3)?,
        notes: row.get(4)?,
        is_completed: row.get::<_, i32>(5)? != 0,
        priority: Priority::from_i32(row.get(6)?),
        position: row.get(7)?,
        due_date: row.get(8)?,
        due_time: row.get(9)?,
        duration_minutes: row.get::<_, Option<i64>>(10)?.unwrap_or(60),
        is_collapsed: row.get::<_, i32>(11)? != 0,
        gcal_event_id: row.get(12)?,
        gcal_recurring_event_id: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        last_synced_at: row.get(16)?,
        deleted_at: row.get(17)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_seeds_default_inbox_and_daily_without_duplicates() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let workspaces = db.list_workspaces().expect("list workspaces");
        assert_eq!(workspaces.len(), 2);
        assert_eq!(workspaces[0].name, "Inbox");
        assert_eq!(workspaces[0].kind, WorkspaceKind::Regular);
        assert_eq!(workspaces[0].position, 0);
        assert!(!workspaces[0].id.is_empty());
        assert_eq!(workspaces[1].name, "Daily");
        assert_eq!(workspaces[1].kind, WorkspaceKind::Daily);
        assert_eq!(workspaces[1].config, Some(DailyConfig::default()));

        db.init_schema_and_seed().expect("re-init");
        let workspaces_after = db.list_workspaces().expect("list workspaces");
        assert_eq!(workspaces_after.len(), 2);
    }

    #[test]
    fn deleted_daily_workspace_is_not_reseeded_and_config_persists() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let workspaces = db.list_workspaces().unwrap();
        let inbox = workspaces[0].clone();
        let daily = workspaces[1].clone();

        let updated_cfg = DailyConfig {
            include_overdue: false,
            show_completed: true,
            excluded_workspace_ids: vec![inbox.id.clone()],
            default_workspace_id: Some(inbox.id.clone()),
        };
        db.update_workspace_config(&daily.id, &updated_cfg).unwrap();
        let reloaded = db
            .list_workspaces()
            .unwrap()
            .into_iter()
            .find(|w| w.id == daily.id)
            .unwrap();
        assert_eq!(reloaded.config.as_ref(), Some(&updated_cfg));

        db.soft_delete_workspace(&daily.id).unwrap();
        db.init_schema_and_seed().unwrap();
        let after_reinit = db.list_workspaces().unwrap();
        assert_eq!(after_reinit.len(), 1);
        assert_eq!(after_reinit[0].id, inbox.id);
    }

    #[test]
    fn startup_purge_removes_only_unsynced_soft_deletes() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let ws = &db.list_workspaces().unwrap()[0];

        let t_local = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Local deleted".into(),
                position: 0,
            })
            .unwrap();
        let t_synced = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Synced deleted".into(),
                position: 1,
            })
            .unwrap();

        db.conn
            .execute(
                "UPDATE tasks SET gcal_event_id = 'gcal-123' WHERE id = ?1",
                params![t_synced.id],
            )
            .unwrap();

        db.soft_delete_task_subtree(&t_local.id).unwrap();
        db.soft_delete_task_subtree(&t_synced.id).unwrap();

        db.purge_orphaned_soft_deletes().unwrap();

        let count_local: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM tasks WHERE id = ?1",
                params![t_local.id],
                |r| r.get(0),
            )
            .unwrap();
        let count_synced: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM tasks WHERE id = ?1",
                params![t_synced.id],
                |r| r.get(0),
            )
            .unwrap();

        assert_eq!(count_local, 0);
        assert_eq!(count_synced, 1);
    }

    #[test]
    fn create_and_list_tasks_ordered_by_position() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let ws = &db.list_workspaces().unwrap()[0];

        let root_b = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Second".into(),
                position: 1,
            })
            .unwrap();
        let root_a = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "First".into(),
                position: 0,
            })
            .unwrap();
        let child = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: Some(root_a.id.clone()),
                title: "Subtask".into(),
                position: 0,
            })
            .unwrap();

        let tasks = db.list_tasks_by_workspace(&ws.id).unwrap();
        assert_eq!(tasks.len(), 3);
        assert_eq!(tasks[0].id, root_a.id);
        assert_eq!(tasks[1].id, child.id);
        assert_eq!(tasks[2].id, root_b.id);
    }

    #[test]
    fn soft_delete_and_restore_recursive_subtree() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let ws = &db.list_workspaces().unwrap()[0];

        let root = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Root".into(),
                position: 0,
            })
            .unwrap();
        let child = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: Some(root.id.clone()),
                title: "Child".into(),
                position: 0,
            })
            .unwrap();
        let grandchild = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: Some(child.id.clone()),
                title: "Grandchild".into(),
                position: 0,
            })
            .unwrap();
        let sibling = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Sibling".into(),
                position: 1,
            })
            .unwrap();

        db.soft_delete_task_subtree(&root.id).unwrap();
        let active_after_delete = db.list_tasks_by_workspace(&ws.id).unwrap();
        assert_eq!(active_after_delete.len(), 1);
        assert_eq!(active_after_delete[0].id, sibling.id);

        db.restore_task_subtree(&root.id).unwrap();
        let active_after_restore = db.list_tasks_by_workspace(&ws.id).unwrap();
        assert_eq!(active_after_restore.len(), 4);
        assert!(active_after_restore.iter().any(|t| t.id == grandchild.id));
    }

    #[test]
    fn swap_task_and_workspace_positions() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let ws1 = db.list_workspaces().unwrap()[0].clone();
        let ws2 = db.create_workspace("Work", 1).unwrap();

        db.swap_workspace_positions(&ws1.id, &ws2.id).unwrap();
        let wss = db.list_workspaces().unwrap();
        assert_eq!(wss[0].id, ws2.id);
        assert_eq!(wss[1].id, ws1.id);

        let t1 = db
            .create_task(&NewTask {
                workspace_id: ws1.id.clone(),
                parent_id: None,
                title: "A".into(),
                position: 0,
            })
            .unwrap();
        let t2 = db
            .create_task(&NewTask {
                workspace_id: ws1.id.clone(),
                parent_id: None,
                title: "B".into(),
                position: 1,
            })
            .unwrap();

        db.swap_task_positions(&t1.id, &t2.id).unwrap();
        let tasks = db.list_tasks_by_workspace(&ws1.id).unwrap();
        assert_eq!(tasks[0].id, t2.id);
        assert_eq!(tasks[1].id, t1.id);
    }

    #[test]
    fn mutations_bump_updated_at() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let ws = &db.list_workspaces().unwrap()[0];
        let task = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Initial".into(),
                position: 0,
            })
            .unwrap();

        let old_ts = "2020-01-01T00:00:00+00:00";
        let reset_ts = || {
            db.conn
                .execute(
                    "UPDATE tasks SET updated_at = ?1 WHERE id = ?2",
                    params![old_ts, task.id],
                )
                .unwrap();
        };
        let get_ts = || -> String {
            db.conn
                .query_row(
                    "SELECT updated_at FROM tasks WHERE id = ?1",
                    params![task.id],
                    |r| r.get(0),
                )
                .unwrap()
        };

        reset_ts();
        db.rename_task(&task.id, "Renamed").unwrap();
        assert_ne!(get_ts(), old_ts);

        reset_ts();
        db.set_task_completed(&task.id, true).unwrap();
        assert_ne!(get_ts(), old_ts);

        reset_ts();
        db.set_task_priority(&task.id, Priority::High).unwrap();
        assert_ne!(get_ts(), old_ts);

        reset_ts();
        db.set_task_due(&task.id, Some("2026-12-15"), Some("14:30"))
            .unwrap();
        assert_ne!(get_ts(), old_ts);

        reset_ts();
        db.soft_delete_task_subtree(&task.id).unwrap();
        assert_ne!(get_ts(), old_ts);
    }

    #[test]
    fn set_task_notes_stores_updates_and_clears_whitespace() {
        let db = Database::open_in_memory().unwrap();
        db.init_schema_and_seed().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let task = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "With notes".into(),
                position: 0,
            })
            .unwrap();
        assert_eq!(task.notes, None);

        db.set_task_notes(&task.id, Some("# Заголовок\n- пункт"))
            .unwrap();
        let loaded = db
            .list_tasks_by_workspace(&ws.id)
            .unwrap()
            .into_iter()
            .find(|t| t.id == task.id)
            .unwrap();
        assert_eq!(loaded.notes.as_deref(), Some("# Заголовок\n- пункт"));

        db.set_task_notes(&task.id, Some("   \n\t  ")).unwrap();
        let cleared = db
            .list_tasks_by_workspace(&ws.id)
            .unwrap()
            .into_iter()
            .find(|t| t.id == task.id)
            .unwrap();
        assert_eq!(cleared.notes, None);
    }

    #[test]
    fn pending_gcal_push_and_delete_queries() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();

        let no_date = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "No date".into(),
                position: 0,
            })
            .unwrap();

        let with_date = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "With date".into(),
                position: 1,
            })
            .unwrap();
        db.set_task_due(&with_date.id, Some("2026-12-10"), None)
            .unwrap();

        let push = db.list_tasks_pending_gcal_push().unwrap();
        assert_eq!(push.len(), 1);
        assert_eq!(push[0].id, with_date.id);

        // Mark synced with timestamp in the future relative to updated_at
        db.mark_task_gcal_synced(&with_date.id, "ev-1", "2099-01-01T00:00:00Z")
            .unwrap();
        assert!(db.list_tasks_pending_gcal_push().unwrap().is_empty());

        // Clear due date -> appears in pending delete
        db.set_task_due(&with_date.id, None, None).unwrap();
        let del = db.list_tasks_pending_gcal_delete().unwrap();
        assert_eq!(del.len(), 1);
        assert_eq!(del[0].id, with_date.id);

        // Clear link removes from pending delete
        db.clear_task_gcal_link(&with_date.id).unwrap();
        assert!(db.list_tasks_pending_gcal_delete().unwrap().is_empty());
        assert_eq!(no_date.due_date, None);
    }

    #[test]
    fn create_and_update_task_from_gcal() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();

        let created = db
            .create_task_from_gcal(
                &ws.id,
                "Meeting",
                Some("Agenda"),
                Some("2026-12-11"),
                Some("10:00"),
                45,
                "gcal-123",
                None,
                "2026-12-09T10:00:00Z",
                "2026-12-09T10:00:01Z",
            )
            .unwrap();
        assert_eq!(created.gcal_event_id.as_deref(), Some("gcal-123"));
        assert_eq!(created.duration_minutes, 45);

        let found = db
            .find_task_by_gcal_event_id("gcal-123")
            .unwrap()
            .expect("should find task");
        assert_eq!(found.id, created.id);

        db.update_task_from_gcal(
            &created.id,
            "Meeting Updated",
            None,
            Some("2026-12-12"),
            None,
            60,
            None,
            "2026-12-09T11:00:00Z",
            "2026-12-09T11:00:01Z",
        )
        .unwrap();
        let updated = db.find_task_by_gcal_event_id("gcal-123").unwrap().unwrap();
        assert_eq!(updated.title, "Meeting Updated");
        assert_eq!(updated.notes, None);
        assert_eq!(updated.due_date.as_deref(), Some("2026-12-12"));
        assert_eq!(updated.due_time, None);

        db.soft_delete_and_unlink_gcal_task(&created.id).unwrap();
        assert!(db.find_task_by_gcal_event_id("gcal-123").unwrap().is_none());
    }

    #[test]
    fn recurring_helpers_and_migration_work() {
        // Simulate legacy DB without gcal_recurring_event_id column.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE workspaces (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, position INTEGER NOT NULL,
                created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
            );
            CREATE TABLE tasks (
                id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, parent_id TEXT,
                title TEXT NOT NULL, notes TEXT, is_completed INTEGER NOT NULL DEFAULT 0,
                priority INTEGER NOT NULL DEFAULT 0, position INTEGER NOT NULL,
                due_date TEXT, due_time TEXT, duration_minutes INTEGER DEFAULT 60,
                is_collapsed INTEGER NOT NULL DEFAULT 0, gcal_event_id TEXT,
                created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                last_synced_at TEXT, deleted_at TEXT
            );",
        )
        .unwrap();
        let db = Database { conn };
        db.configure_and_init().unwrap();

        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let local = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Local".to_string(),
                position: 0,
            })
            .unwrap();
        let rec1 = db
            .create_task_from_gcal(
                &ws.id,
                "Birthday",
                None,
                Some("2027-09-28"),
                None,
                60,
                "master_20270928",
                Some("master"),
                "2026-12-09T10:00:00Z",
                "2026-12-09T10:00:01Z",
            )
            .unwrap();
        assert_eq!(rec1.gcal_recurring_event_id.as_deref(), Some("master"));
        assert_eq!(
            db.find_active_task_by_gcal_recurring_id("master")
                .unwrap()
                .map(|t| t.id),
            Some(rec1.id.clone())
        );

        // Completing rec1 removes it from active recurring and queues it for next-instance lookup.
        db.set_task_completed(&rec1.id, true).unwrap();
        assert!(db
            .find_active_task_by_gcal_recurring_id("master")
            .unwrap()
            .is_none());
        assert_eq!(
            db.list_completed_recurring_ids_without_active().unwrap(),
            vec!["master".to_string()]
        );

        // Creating next active instance removes the series from needing-next list.
        let rec2 = db
            .create_task_from_gcal(
                &ws.id,
                "Birthday",
                None,
                Some("2028-09-28"),
                None,
                60,
                "master_20280928",
                Some("master"),
                "2026-12-09T10:00:00Z",
                "2026-12-09T10:00:01Z",
            )
            .unwrap();
        assert!(db
            .list_completed_recurring_ids_without_active()
            .unwrap()
            .is_empty());

        // clear_synced_gcal_tasks deletes only gcal-linked tasks and keeps local ones.
        let cleared = db.clear_synced_gcal_tasks().unwrap();
        assert_eq!(cleared, 2);
        assert!(db
            .find_active_task_by_gcal_recurring_id("master")
            .unwrap()
            .is_none());
        let remaining = db.list_tasks_by_workspace(&ws.id).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, local.id);
        let _ = rec2;
    }
}
