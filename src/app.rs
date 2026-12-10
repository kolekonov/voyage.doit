use std::path::PathBuf;
use std::sync::mpsc::Sender;

use anyhow::Result;
use chrono::{Local, NaiveDate};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::date::parse_due_input;
use crate::db::Database;
use crate::gcal::config::GcalConfig;
use crate::gcal::sync::resolve_target_workspace_id;
use crate::gcal::worker::{SyncCommand, SyncEvent};
use crate::input::{normalize_ru_char, MultiLineBuffer, TextBuffer};
use crate::models::{
    DailyConfig, FilterMode, FocusPane, Mode, NewTask, SortMode, Task, Workspace, WorkspaceKind,
};
use crate::tree::{build_daily_view, build_visible_tasks, DailyRow, FlatTaskItem};
use crate::undo::{UndoAction, UndoStack};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineTarget {
    CreateWorkspace,
    CreateDailyWorkspace,
    RenameWorkspace {
        workspace_id: String,
        prev_name: String,
    },
    CreateSiblingTask {
        workspace_id: String,
        parent_id: Option<String>,
        insert_position: i64,
        depth: usize,
        after_visible_idx: Option<usize>,
        due_date: Option<String>,
    },
    CreateChildTask {
        workspace_id: String,
        parent_id: String,
        insert_position: i64,
        depth: usize,
        after_visible_idx: usize,
    },
    RenameTask {
        task_id: String,
        prev_title: String,
    },
}

#[derive(Debug, Clone)]
pub struct InlineEditState {
    pub target: InlineTarget,
    pub buffer: TextBuffer,
}

#[derive(Debug, Clone)]
pub struct DateEditState {
    pub task_id: String,
    pub prev_due_date: Option<String>,
    pub prev_due_time: Option<String>,
    pub buffer: TextBuffer,
}

#[derive(Debug, Clone)]
pub struct DescriptionModalState {
    pub task_id: String,
    pub task_title: String,
    pub prev_notes: Option<String>,
    pub scroll_offset: u16,
    pub editor: MultiLineBuffer,
}

#[derive(Debug, Clone)]
pub struct DailyConfigModalState {
    pub workspace_id: String,
    pub workspace_name: String,
    pub config: DailyConfig,
    pub selected_row: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GcalStatus {
    #[default]
    Disabled,
    Idle,
    Syncing,
    Ok,
    Error,
}

impl GcalStatus {
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Disabled => None,
            Self::Idle => Some("GCal:idle"),
            Self::Syncing => Some("GCal:sync"),
            Self::Ok => Some("GCal:ok"),
            Self::Error => Some("GCal:err"),
        }
    }
}

pub struct App {
    pub db: Database,
    pub workspaces: Vec<Workspace>,
    pub selected_workspace_idx: usize,
    pub all_active_tasks: Vec<Task>,
    pub workspace_tasks: Vec<Task>,
    pub visible_tasks: Vec<FlatTaskItem>,
    pub daily_rows: Vec<DailyRow>,
    pub selected_task_idx: usize,
    pub focus: FocusPane,
    pub mode: Mode,
    pub filter: FilterMode,
    pub sort: SortMode,
    pub show_completed: bool,
    pub search_query: String,
    pub status_message: Option<String>,
    pub should_quit: bool,
    pub today: NaiveDate,
    pub pending_g: bool,
    pub pending_d: bool,
    pub inline_edit: Option<InlineEditState>,
    pub date_edit: Option<DateEditState>,
    pub description_modal: Option<DescriptionModalState>,
    pub daily_config_modal: Option<DailyConfigModalState>,
    pub search_buffer: TextBuffer,
    pub prev_search_query: String,
    pub undo_stack: UndoStack,
    pub gcal_status: GcalStatus,
    pub gcal_target_workspace_id: Option<String>,
    gcal_config_path: Option<PathBuf>,
    sync_tx: Option<Sender<SyncCommand>>,
}

impl App {
    pub fn new(db: Database) -> Result<Self> {
        Self::new_with_today(db, Local::now().date_naive())
    }

    pub fn new_with_today(db: Database, today: NaiveDate) -> Result<Self> {
        let mut app = Self {
            db,
            workspaces: Vec::new(),
            selected_workspace_idx: 0,
            all_active_tasks: Vec::new(),
            workspace_tasks: Vec::new(),
            visible_tasks: Vec::new(),
            daily_rows: Vec::new(),
            selected_task_idx: 0,
            focus: FocusPane::Tasks,
            mode: Mode::Normal,
            filter: FilterMode::All,
            sort: SortMode::Manual,
            show_completed: true,
            search_query: String::new(),
            status_message: None,
            should_quit: false,
            today,
            pending_g: false,
            pending_d: false,
            inline_edit: None,
            date_edit: None,
            description_modal: None,
            daily_config_modal: None,
            search_buffer: TextBuffer::default(),
            prev_search_query: String::new(),
            undo_stack: UndoStack::default(),
            gcal_status: GcalStatus::Disabled,
            gcal_target_workspace_id: None,
            gcal_config_path: None,
            sync_tx: None,
        };
        app.reload()?;
        Ok(app)
    }

    pub fn attach_sync_sender(&mut self, tx: Sender<SyncCommand>) {
        self.sync_tx = Some(tx);
        self.gcal_status = GcalStatus::Idle;
    }

    pub fn attach_gcal_config(&mut self, path: PathBuf) -> Result<()> {
        if let Some(cfg) = GcalConfig::load_optional(&path)? {
            self.gcal_target_workspace_id = resolve_target_workspace_id(&self.db, &cfg).ok();
        }
        self.gcal_config_path = Some(path);
        Ok(())
    }

    pub fn trigger_gcal_sync(&mut self) {
        if let Some(tx) = &self.sync_tx {
            if tx.send(SyncCommand::SyncNow).is_ok() {
                self.gcal_status = GcalStatus::Syncing;
            }
        }
    }

    pub fn handle_sync_event(&mut self, event: SyncEvent) -> Result<()> {
        match event {
            SyncEvent::Started => {
                self.gcal_status = GcalStatus::Syncing;
            }
            SyncEvent::Completed(stats) => {
                self.gcal_status = GcalStatus::Ok;
                if stats.has_changes()
                    && !matches!(
                        self.mode,
                        Mode::InlineInput | Mode::DateInput | Mode::DescriptionEdit
                    )
                {
                    self.reload_preserving_selection()?;
                }
            }
            SyncEvent::Error(err) => {
                self.gcal_status = GcalStatus::Error;
                self.status_message = Some(format!("GCal: {err}"));
            }
        }
        Ok(())
    }

    pub fn reload_preserving_selection(&mut self) -> Result<()> {
        let selected_ws_id = self.current_workspace().map(|w| w.id.clone());
        let selected_task_id = self.current_task().map(|t| t.task.id.clone());
        self.reload()?;
        if let Some(ws_id) = selected_ws_id {
            if let Some(idx) = self.workspaces.iter().position(|w| w.id == ws_id) {
                self.selected_workspace_idx = idx;
                self.reload()?;
            }
        }
        if let Some(task_id) = selected_task_id {
            self.select_task_by_id(&task_id);
        }
        Ok(())
    }

    pub fn reload(&mut self) -> Result<()> {
        self.workspaces = self.db.list_workspaces()?;
        if self.workspaces.is_empty() {
            self.selected_workspace_idx = 0;
        } else if self.selected_workspace_idx >= self.workspaces.len() {
            self.selected_workspace_idx = self.workspaces.len() - 1;
        }

        self.all_active_tasks = self.db.list_all_active_tasks()?;

        if let Some(ws) = self.current_workspace() {
            self.workspace_tasks = self.db.list_tasks_by_workspace(&ws.id)?;
        } else {
            self.workspace_tasks.clear();
        }

        self.rebuild_visible_tasks();
        Ok(())
    }

    pub fn rebuild_visible_tasks(&mut self) {
        if let Some(ws) = self.current_workspace().cloned() {
            if ws.kind == WorkspaceKind::Daily {
                let config = ws.config.unwrap_or_default();
                let (items, rows) = build_daily_view(
                    &self.all_active_tasks,
                    &self.workspaces,
                    &config,
                    self.sort,
                    &self.search_query,
                    self.today,
                );
                self.visible_tasks = items;
                self.daily_rows = rows;
                if self.visible_tasks.is_empty() {
                    self.selected_task_idx = 0;
                } else if self.selected_task_idx >= self.visible_tasks.len() {
                    self.selected_task_idx = self.visible_tasks.len() - 1;
                }
                return;
            }
        }
        self.daily_rows.clear();
        self.visible_tasks = build_visible_tasks(
            &self.workspace_tasks,
            self.filter,
            self.sort,
            &self.search_query,
            self.show_completed,
            self.today,
        );
        if self.visible_tasks.is_empty() {
            self.selected_task_idx = 0;
        } else if self.selected_task_idx >= self.visible_tasks.len() {
            self.selected_task_idx = self.visible_tasks.len() - 1;
        }
    }

    pub fn resolve_daily_default_workspace_id(&self, config: &DailyConfig) -> Option<String> {
        if let Some(id) = config.default_workspace_id.as_deref() {
            if self
                .workspaces
                .iter()
                .any(|w| w.id == id && w.kind == WorkspaceKind::Regular)
            {
                return Some(id.to_string());
            }
        }
        self.workspaces
            .iter()
            .find(|w| w.kind == WorkspaceKind::Regular)
            .map(|w| w.id.clone())
    }

    pub fn current_workspace(&self) -> Option<&Workspace> {
        self.workspaces.get(self.selected_workspace_idx)
    }

    pub fn current_task(&self) -> Option<&FlatTaskItem> {
        self.visible_tasks.get(self.selected_task_idx)
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Result<()> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return Ok(());
        }

        match self.mode {
            Mode::Help => {
                let code = match key.code {
                    KeyCode::Char(c) => KeyCode::Char(normalize_ru_char(c)),
                    other => other,
                };
                match code {
                    KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => {
                        self.mode = Mode::Normal;
                    }
                    _ => {}
                }
                Ok(())
            }
            Mode::Normal => self.handle_normal_key(key),
            Mode::InlineInput => self.handle_inline_key(key),
            Mode::DateInput => self.handle_date_key(key),
            Mode::Search => self.handle_search_key(key),
            Mode::DescriptionView => self.handle_description_view_key(key),
            Mode::DescriptionEdit => self.handle_description_edit_key(key),
            Mode::DailyConfig => self.handle_daily_config_key(key),
        }
    }

    fn handle_normal_key(&mut self, key: KeyEvent) -> Result<()> {
        self.status_message = None;

        let normalized = match key.code {
            // Keep '.' as toggle-completed on EN; RU 'ю' also normalizes to '.'.
            KeyCode::Char('.') => KeyCode::Char('.'),
            KeyCode::Char(c) => KeyCode::Char(normalize_ru_char(c)),
            other => other,
        };

        if self.pending_g {
            self.pending_g = false;
            if normalized == KeyCode::Char('g') {
                return self.jump_first();
            }
        }

        if self.pending_d {
            self.pending_d = false;
            if normalized == KeyCode::Char('d') {
                return self.delete_selected();
            }
        }

        match normalized {
            KeyCode::Char('g') => {
                self.pending_g = true;
            }
            KeyCode::Char('d') => {
                self.pending_d = true;
            }
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Tab => {
                self.focus = match self.focus {
                    FocusPane::Workspaces => FocusPane::Tasks,
                    FocusPane::Tasks => FocusPane::Workspaces,
                };
            }
            KeyCode::Char('j') | KeyCode::Down => self.move_down()?,
            KeyCode::Char('k') | KeyCode::Up => self.move_up()?,
            KeyCode::Char('G') => self.jump_last()?,
            KeyCode::Char('h') | KeyCode::Left => self.handle_left()?,
            KeyCode::Char('l') | KeyCode::Right => self.handle_right()?,
            KeyCode::Char(' ') => self.toggle_complete()?,
            KeyCode::Char('p') => self.cycle_priority()?,
            KeyCode::Char('a') => self.start_add_inline()?,
            KeyCode::Char('A') => match self.focus {
                FocusPane::Workspaces => self.start_add_daily_workspace_inline(),
                FocusPane::Tasks => self.start_add_child_inline()?,
            },
            KeyCode::Char('c') => {
                if self.focus == FocusPane::Workspaces {
                    self.open_daily_config_modal();
                }
            }
            KeyCode::Char('C') => {
                if self.focus == FocusPane::Workspaces {
                    self.set_gcal_target_workspace()?;
                }
            }
            KeyCode::Char('r') => self.start_rename_inline(),
            KeyCode::Char('u') => self.undo_last()?,
            KeyCode::Char('J') => self.move_item_down()?,
            KeyCode::Char('K') => self.move_item_up()?,
            KeyCode::Char('t') => self.start_date_input(),
            KeyCode::Char('.') => {
                self.show_completed = !self.show_completed;
                self.rebuild_visible_tasks();
            }
            KeyCode::Char('f') => {
                self.filter = self.filter.next();
                self.rebuild_visible_tasks();
            }
            KeyCode::Char('s') => {
                self.sort = self.sort.next();
                self.rebuild_visible_tasks();
            }
            KeyCode::Char('S') => self.trigger_gcal_sync(),
            KeyCode::Char('/') => self.start_search(),
            KeyCode::Enter => self.handle_enter(),
            KeyCode::Esc => self.reset_search_or_filter(),
            _ => {}
        }
        Ok(())
    }

    fn handle_enter(&mut self) {
        match self.focus {
            FocusPane::Workspaces => {
                self.focus = FocusPane::Tasks;
            }
            FocusPane::Tasks => {
                let Some(item) = self.visible_tasks.get(self.selected_task_idx) else {
                    return;
                };
                let task = &item.task;
                self.description_modal = Some(DescriptionModalState {
                    task_id: task.id.clone(),
                    task_title: task.title.clone(),
                    prev_notes: task.notes.clone(),
                    scroll_offset: 0,
                    editor: MultiLineBuffer::new(task.notes.as_deref().unwrap_or("")),
                });
                self.mode = Mode::DescriptionView;
            }
        }
    }

    fn handle_description_view_key(&mut self, key: KeyEvent) -> Result<()> {
        let normalized = match key.code {
            KeyCode::Char(c) => KeyCode::Char(normalize_ru_char(c)),
            other => other,
        };

        match normalized {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => {
                self.description_modal = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Char('e') | KeyCode::Char('i') => {
                if let Some(modal) = &mut self.description_modal {
                    modal.editor = MultiLineBuffer::new(modal.prev_notes.as_deref().unwrap_or(""));
                    self.mode = Mode::DescriptionEdit;
                }
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if let Some(modal) = &mut self.description_modal {
                    modal.scroll_offset = modal.scroll_offset.saturating_add(1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if let Some(modal) = &mut self.description_modal {
                    modal.scroll_offset = modal.scroll_offset.saturating_sub(1);
                }
            }
            KeyCode::PageDown => {
                if let Some(modal) = &mut self.description_modal {
                    modal.scroll_offset = modal.scroll_offset.saturating_add(10);
                }
            }
            KeyCode::PageUp => {
                if let Some(modal) = &mut self.description_modal {
                    modal.scroll_offset = modal.scroll_offset.saturating_sub(10);
                }
            }
            KeyCode::Char('g') | KeyCode::Home => {
                if let Some(modal) = &mut self.description_modal {
                    modal.scroll_offset = 0;
                }
            }
            KeyCode::Char('G') | KeyCode::End => {
                if let Some(modal) = &mut self.description_modal {
                    modal.scroll_offset = u16::MAX;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_description_edit_key(&mut self, key: KeyEvent) -> Result<()> {
        let is_ctrl_s = key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char(c) if normalize_ru_char(c) == 's');

        if is_ctrl_s {
            return self.commit_description_edit();
        }

        if key.code == KeyCode::Esc {
            self.mode = Mode::DescriptionView;
            return Ok(());
        }

        if let Some(modal) = &mut self.description_modal {
            modal.editor.handle_key(key);
        }
        Ok(())
    }

    fn commit_description_edit(&mut self) -> Result<()> {
        let Some(modal) = self.description_modal.take() else {
            self.mode = Mode::Normal;
            return Ok(());
        };

        let raw_text = modal.editor.text();
        let next_notes = (!raw_text.trim().is_empty()).then_some(raw_text);

        if next_notes != modal.prev_notes {
            self.db
                .set_task_notes(&modal.task_id, next_notes.as_deref())?;
            self.undo_stack.push(UndoAction::UpdateTaskNotes {
                task_id: modal.task_id.clone(),
                prev_notes: modal.prev_notes,
            });
            self.reload()?;
            self.select_task_by_id(&modal.task_id);
            self.trigger_gcal_sync();
        }

        self.mode = Mode::Normal;
        Ok(())
    }

    fn handle_inline_key(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Esc => {
                self.inline_edit = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Enter => {
                self.commit_inline_edit()?;
            }
            _ => {
                if let Some(edit) = &mut self.inline_edit {
                    edit.buffer.handle_key(key);
                }
            }
        }
        Ok(())
    }

    fn start_date_input(&mut self) {
        if self.focus != FocusPane::Tasks {
            return;
        }
        let Some(item) = self.current_task().cloned() else {
            return;
        };
        let prefill = match (&item.task.due_date, &item.task.due_time) {
            (Some(d), Some(t)) => format!("{d} {t}"),
            (Some(d), None) => d.clone(),
            _ => String::new(),
        };
        self.date_edit = Some(DateEditState {
            task_id: item.task.id,
            prev_due_date: item.task.due_date,
            prev_due_time: item.task.due_time,
            buffer: TextBuffer::new(prefill),
        });
        self.mode = Mode::DateInput;
    }

    fn handle_date_key(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Esc => {
                self.date_edit = None;
                self.status_message = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Enter => {
                let Some(edit) = self.date_edit.as_ref() else {
                    self.mode = Mode::Normal;
                    return Ok(());
                };
                match parse_due_input(
                    edit.buffer.text(),
                    edit.prev_due_date.as_deref(),
                    self.today,
                ) {
                    Ok((due_date, due_time)) => {
                        let edit = self.date_edit.take().unwrap();
                        self.db.set_task_due(
                            &edit.task_id,
                            due_date.as_deref(),
                            due_time.as_deref(),
                        )?;
                        self.undo_stack.push(UndoAction::SetDue {
                            task_id: edit.task_id.clone(),
                            prev_due_date: edit.prev_due_date,
                            prev_due_time: edit.prev_due_time,
                        });
                        self.status_message = None;
                        self.mode = Mode::Normal;
                        self.reload()?;
                        self.select_task_by_id(&edit.task_id);
                        self.trigger_gcal_sync();
                    }
                    Err(_) => {
                        self.status_message = Some("Invalid date format".to_string());
                    }
                }
            }
            _ => {
                self.status_message = None;
                if let Some(edit) = &mut self.date_edit {
                    edit.buffer.handle_key(key);
                }
            }
        }
        Ok(())
    }

    fn start_search(&mut self) {
        self.prev_search_query = self.search_query.clone();
        self.search_buffer = TextBuffer::new(self.search_query.clone());
        self.mode = Mode::Search;
    }

    fn handle_search_key(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Esc => {
                self.search_query = std::mem::take(&mut self.prev_search_query);
                self.mode = Mode::Normal;
                self.rebuild_visible_tasks();
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
            }
            _ => {
                if self.search_buffer.handle_key(key) {
                    self.search_query = self.search_buffer.text().to_string();
                    self.rebuild_visible_tasks();
                }
            }
        }
        Ok(())
    }

    fn reset_search_or_filter(&mut self) {
        if !self.search_query.is_empty() {
            self.search_query.clear();
            self.rebuild_visible_tasks();
        } else if self.filter != FilterMode::All {
            self.filter = FilterMode::All;
            self.rebuild_visible_tasks();
        }
    }

    fn move_down(&mut self) -> Result<()> {
        match self.focus {
            FocusPane::Workspaces => {
                if self.selected_workspace_idx + 1 < self.workspaces.len() {
                    self.selected_workspace_idx += 1;
                    self.selected_task_idx = 0;
                    self.reload()?;
                }
            }
            FocusPane::Tasks => {
                if self.selected_task_idx + 1 < self.visible_tasks.len() {
                    self.selected_task_idx += 1;
                }
            }
        }
        Ok(())
    }

    fn move_up(&mut self) -> Result<()> {
        match self.focus {
            FocusPane::Workspaces => {
                if self.selected_workspace_idx > 0 {
                    self.selected_workspace_idx -= 1;
                    self.selected_task_idx = 0;
                    self.reload()?;
                }
            }
            FocusPane::Tasks => {
                if self.selected_task_idx > 0 {
                    self.selected_task_idx -= 1;
                }
            }
        }
        Ok(())
    }

    fn jump_first(&mut self) -> Result<()> {
        match self.focus {
            FocusPane::Workspaces => {
                if self.selected_workspace_idx != 0 {
                    self.selected_workspace_idx = 0;
                    self.selected_task_idx = 0;
                    self.reload()?;
                }
            }
            FocusPane::Tasks => {
                self.selected_task_idx = 0;
            }
        }
        Ok(())
    }

    fn jump_last(&mut self) -> Result<()> {
        match self.focus {
            FocusPane::Workspaces => {
                if !self.workspaces.is_empty() {
                    let last = self.workspaces.len() - 1;
                    if self.selected_workspace_idx != last {
                        self.selected_workspace_idx = last;
                        self.selected_task_idx = 0;
                        self.reload()?;
                    }
                }
            }
            FocusPane::Tasks => {
                if !self.visible_tasks.is_empty() {
                    self.selected_task_idx = self.visible_tasks.len() - 1;
                }
            }
        }
        Ok(())
    }

    fn handle_left(&mut self) -> Result<()> {
        if self.focus == FocusPane::Workspaces {
            return Ok(());
        }
        let Some(item) = self.current_task().cloned() else {
            self.focus = FocusPane::Workspaces;
            return Ok(());
        };

        if item.has_children && !item.task.is_collapsed {
            self.db.set_task_collapsed(&item.task.id, true)?;
            self.reload()?;
            return Ok(());
        }

        if let Some(parent_id) = item.task.parent_id.as_deref() {
            if let Some(parent_idx) = self
                .visible_tasks
                .iter()
                .position(|i| i.task.id == parent_id)
            {
                self.selected_task_idx = parent_idx;
                return Ok(());
            }
        }

        self.focus = FocusPane::Workspaces;
        Ok(())
    }

    fn handle_right(&mut self) -> Result<()> {
        if self.focus == FocusPane::Workspaces {
            self.focus = FocusPane::Tasks;
            return Ok(());
        }
        let Some(item) = self.current_task().cloned() else {
            return Ok(());
        };

        if item.has_children && item.task.is_collapsed {
            self.db.set_task_collapsed(&item.task.id, false)?;
            self.reload()?;
            return Ok(());
        }

        if item.has_children && !item.task.is_collapsed {
            let next_idx = self.selected_task_idx + 1;
            if let Some(next_item) = self.visible_tasks.get(next_idx) {
                if next_item.task.parent_id.as_deref() == Some(item.task.id.as_str()) {
                    self.selected_task_idx = next_idx;
                }
            }
        }
        Ok(())
    }

    fn select_task_by_id(&mut self, id: &str) {
        if let Some(idx) = self
            .visible_tasks
            .iter()
            .position(|item| item.task.id == id)
        {
            self.selected_task_idx = idx;
        }
    }

    fn last_subtree_visible_idx(&self, root_idx: usize) -> usize {
        let Some(root) = self.visible_tasks.get(root_idx) else {
            return root_idx;
        };
        let root_depth = root.depth;
        let mut idx = root_idx;
        while let Some(next) = self.visible_tasks.get(idx + 1) {
            if next.depth <= root_depth {
                break;
            }
            idx += 1;
        }
        idx
    }

    fn toggle_complete(&mut self) -> Result<()> {
        if self.focus != FocusPane::Tasks {
            return Ok(());
        }
        let Some(item) = self.current_task().cloned() else {
            return Ok(());
        };
        let next = !item.task.is_completed;
        self.db.set_task_completed(&item.task.id, next)?;
        self.undo_stack.push(UndoAction::ToggleComplete {
            task_id: item.task.id.clone(),
            prev_completed: item.task.is_completed,
        });
        self.reload()?;
        self.select_task_by_id(&item.task.id);
        Ok(())
    }

    fn cycle_priority(&mut self) -> Result<()> {
        if self.focus != FocusPane::Tasks {
            return Ok(());
        }
        let Some(item) = self.current_task().cloned() else {
            return Ok(());
        };
        let next = item.task.priority.next();
        self.db.set_task_priority(&item.task.id, next)?;
        self.undo_stack.push(UndoAction::SetPriority {
            task_id: item.task.id.clone(),
            prev_priority: item.task.priority,
        });
        self.reload()?;
        self.select_task_by_id(&item.task.id);
        Ok(())
    }

    fn start_add_inline(&mut self) -> Result<()> {
        match self.focus {
            FocusPane::Workspaces => {
                self.inline_edit = Some(InlineEditState {
                    target: InlineTarget::CreateWorkspace,
                    buffer: TextBuffer::new(""),
                });
                self.mode = Mode::InlineInput;
            }
            FocusPane::Tasks => {
                let Some(ws) = self.current_workspace().cloned() else {
                    return Ok(());
                };
                if ws.kind == WorkspaceKind::Daily {
                    let config = ws.config.unwrap_or_default();
                    let Some(target_ws_id) = self.resolve_daily_default_workspace_id(&config)
                    else {
                        self.status_message = Some("No regular workspace available".to_string());
                        return Ok(());
                    };
                    let insert_position = self
                        .all_active_tasks
                        .iter()
                        .filter(|t| t.workspace_id == target_ws_id && t.parent_id.is_none())
                        .map(|t| t.position)
                        .max()
                        .map(|p| p + 1)
                        .unwrap_or(0);
                    let after_visible_idx = if self.visible_tasks.is_empty() {
                        None
                    } else {
                        Some(self.visible_tasks.len() - 1)
                    };
                    self.inline_edit = Some(InlineEditState {
                        target: InlineTarget::CreateSiblingTask {
                            workspace_id: target_ws_id,
                            parent_id: None,
                            insert_position,
                            depth: 0,
                            after_visible_idx,
                            due_date: Some(self.today.format("%Y-%m-%d").to_string()),
                        },
                        buffer: TextBuffer::new(""),
                    });
                    self.mode = Mode::InlineInput;
                    return Ok(());
                }
                let (parent_id, insert_position, depth, after_visible_idx) =
                    if let Some(item) = self.current_task().cloned() {
                        let last_idx = self.last_subtree_visible_idx(self.selected_task_idx);
                        (
                            item.task.parent_id,
                            item.task.position + 1,
                            item.depth,
                            Some(last_idx),
                        )
                    } else {
                        (None, 0, 0, None)
                    };
                self.inline_edit = Some(InlineEditState {
                    target: InlineTarget::CreateSiblingTask {
                        workspace_id: ws.id,
                        parent_id,
                        insert_position,
                        depth,
                        after_visible_idx,
                        due_date: None,
                    },
                    buffer: TextBuffer::new(""),
                });
                self.mode = Mode::InlineInput;
            }
        }
        Ok(())
    }

    fn start_add_child_inline(&mut self) -> Result<()> {
        if self.focus != FocusPane::Tasks {
            return Ok(());
        }
        let Some(item) = self.current_task().cloned() else {
            return Ok(());
        };
        let parent_id = item.task.id.clone();
        if item.task.is_collapsed {
            self.db.set_task_collapsed(&parent_id, false)?;
            self.reload()?;
            self.select_task_by_id(&parent_id);
        }

        let insert_position = self
            .all_active_tasks
            .iter()
            .filter(|t| t.parent_id.as_deref() == Some(parent_id.as_str()))
            .map(|t| t.position)
            .max()
            .map(|p| p + 1)
            .unwrap_or(0);

        let after_visible_idx = self.last_subtree_visible_idx(self.selected_task_idx);
        self.inline_edit = Some(InlineEditState {
            target: InlineTarget::CreateChildTask {
                workspace_id: item.task.workspace_id,
                parent_id,
                insert_position,
                depth: item.depth + 1,
                after_visible_idx,
            },
            buffer: TextBuffer::new(""),
        });
        self.mode = Mode::InlineInput;
        Ok(())
    }

    fn start_add_daily_workspace_inline(&mut self) {
        self.inline_edit = Some(InlineEditState {
            target: InlineTarget::CreateDailyWorkspace,
            buffer: TextBuffer::new("Daily"),
        });
        self.mode = Mode::InlineInput;
    }

    fn open_daily_config_modal(&mut self) {
        let Some(ws) = self.current_workspace().cloned() else {
            return;
        };
        if ws.kind != WorkspaceKind::Daily {
            self.status_message = Some("Config is only available for Daily workspaces".to_string());
            return;
        }
        self.daily_config_modal = Some(DailyConfigModalState {
            workspace_id: ws.id,
            workspace_name: ws.name,
            config: ws.config.unwrap_or_default(),
            selected_row: 0,
        });
        self.mode = Mode::DailyConfig;
    }

    fn set_gcal_target_workspace(&mut self) -> Result<()> {
        let Some(ws) = self.current_workspace().cloned() else {
            return Ok(());
        };
        if ws.kind != WorkspaceKind::Regular {
            self.status_message =
                Some("Select a regular workspace for Google Calendar".to_string());
            return Ok(());
        }
        let Some(cfg_path) = self.gcal_config_path.as_ref() else {
            self.status_message =
                Some("Google Calendar not configured (voyage-doit gcal setup)".to_string());
            return Ok(());
        };
        let Some(mut cfg) = GcalConfig::load_optional(cfg_path)? else {
            self.status_message =
                Some("Google Calendar not configured (voyage-doit gcal setup)".to_string());
            return Ok(());
        };
        cfg.workspace_id = Some(ws.id.clone());
        cfg.save(cfg_path)?;
        self.gcal_target_workspace_id = Some(ws.id);
        self.status_message = Some(format!("GCal target: {}", ws.name));
        Ok(())
    }

    fn handle_daily_config_key(&mut self, key: KeyEvent) -> Result<()> {
        let normalized = match key.code {
            KeyCode::Char(c) => KeyCode::Char(normalize_ru_char(c)),
            other => other,
        };
        let regular_workspaces: Vec<Workspace> = self
            .workspaces
            .iter()
            .filter(|w| w.kind == WorkspaceKind::Regular)
            .cloned()
            .collect();
        let total_rows = 3 + regular_workspaces.len();

        let Some(modal) = &mut self.daily_config_modal else {
            self.mode = Mode::Normal;
            return Ok(());
        };

        match normalized {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('c') => {
                self.daily_config_modal = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if modal.selected_row + 1 < total_rows {
                    modal.selected_row += 1;
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                modal.selected_row = modal.selected_row.saturating_sub(1);
            }
            KeyCode::Char(' ')
            | KeyCode::Enter
            | KeyCode::Char('l')
            | KeyCode::Right
            | KeyCode::Char('h')
            | KeyCode::Left => {
                let is_left = matches!(normalized, KeyCode::Char('h') | KeyCode::Left);
                match modal.selected_row {
                    0 => modal.config.include_overdue = !modal.config.include_overdue,
                    1 => modal.config.show_completed = !modal.config.show_completed,
                    2 => {
                        if !regular_workspaces.is_empty() {
                            let cur_idx =
                                modal.config.default_workspace_id.as_deref().and_then(|id| {
                                    regular_workspaces.iter().position(|w| w.id == id)
                                });
                            let next_idx = match (cur_idx, is_left) {
                                (None, false) => Some(0),
                                (None, true) => Some(regular_workspaces.len() - 1),
                                (Some(i), false) => {
                                    if i + 1 < regular_workspaces.len() {
                                        Some(i + 1)
                                    } else {
                                        None
                                    }
                                }
                                (Some(0), true) => None,
                                (Some(i), true) => Some(i - 1),
                            };
                            modal.config.default_workspace_id =
                                next_idx.map(|i| regular_workspaces[i].id.clone());
                        }
                    }
                    idx => {
                        if let Some(ws) = regular_workspaces.get(idx - 3) {
                            if let Some(pos) = modal
                                .config
                                .excluded_workspace_ids
                                .iter()
                                .position(|id| id == &ws.id)
                            {
                                modal.config.excluded_workspace_ids.remove(pos);
                            } else {
                                modal.config.excluded_workspace_ids.push(ws.id.clone());
                            }
                        }
                    }
                }
                let ws_id = modal.workspace_id.clone();
                let cfg = modal.config.clone();
                self.db.update_workspace_config(&ws_id, &cfg)?;
                self.reload()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn start_rename_inline(&mut self) {
        match self.focus {
            FocusPane::Workspaces => {
                let Some(ws) = self.current_workspace().cloned() else {
                    return;
                };
                self.inline_edit = Some(InlineEditState {
                    target: InlineTarget::RenameWorkspace {
                        workspace_id: ws.id,
                        prev_name: ws.name.clone(),
                    },
                    buffer: TextBuffer::new(ws.name),
                });
                self.mode = Mode::InlineInput;
            }
            FocusPane::Tasks => {
                let Some(item) = self.current_task().cloned() else {
                    return;
                };
                self.inline_edit = Some(InlineEditState {
                    target: InlineTarget::RenameTask {
                        task_id: item.task.id,
                        prev_title: item.task.title.clone(),
                    },
                    buffer: TextBuffer::new(item.task.title),
                });
                self.mode = Mode::InlineInput;
            }
        }
    }

    fn commit_inline_edit(&mut self) -> Result<()> {
        let Some(edit) = self.inline_edit.take() else {
            self.mode = Mode::Normal;
            return Ok(());
        };
        self.mode = Mode::Normal;

        let text = edit.buffer.text().trim();
        if text.is_empty() {
            return Ok(());
        }

        match edit.target {
            InlineTarget::CreateWorkspace => {
                let pos = self
                    .workspaces
                    .iter()
                    .map(|w| w.position)
                    .max()
                    .map(|p| p + 1)
                    .unwrap_or(0);
                let created = self.db.create_workspace(text, pos)?;
                self.reload()?;
                if let Some(idx) = self.workspaces.iter().position(|w| w.id == created.id) {
                    self.selected_workspace_idx = idx;
                    self.selected_task_idx = 0;
                    self.reload()?;
                }
            }
            InlineTarget::CreateDailyWorkspace => {
                let pos = self
                    .workspaces
                    .iter()
                    .map(|w| w.position)
                    .max()
                    .map(|p| p + 1)
                    .unwrap_or(0);
                let created = self.db.create_workspace_with_kind(
                    text,
                    pos,
                    WorkspaceKind::Daily,
                    Some(&DailyConfig::default()),
                )?;
                self.reload()?;
                if let Some(idx) = self.workspaces.iter().position(|w| w.id == created.id) {
                    self.selected_workspace_idx = idx;
                    self.selected_task_idx = 0;
                    self.reload()?;
                }
            }
            InlineTarget::RenameWorkspace {
                workspace_id,
                prev_name,
            } => {
                if text != prev_name {
                    self.db.rename_workspace(&workspace_id, text)?;
                    self.undo_stack.push(UndoAction::RenameWorkspace {
                        workspace_id,
                        prev_name,
                    });
                    self.reload()?;
                }
            }
            InlineTarget::CreateSiblingTask {
                workspace_id,
                parent_id,
                insert_position,
                due_date,
                ..
            } => {
                self.db.shift_sibling_positions_from(
                    &workspace_id,
                    parent_id.as_deref(),
                    insert_position,
                )?;
                let created = self.db.create_task(&NewTask {
                    workspace_id,
                    parent_id,
                    title: text.to_string(),
                    position: insert_position,
                })?;
                if due_date.is_some() {
                    self.db
                        .set_task_due(&created.id, due_date.as_deref(), None)?;
                }
                self.reload()?;
                self.select_task_by_id(&created.id);
            }
            InlineTarget::CreateChildTask {
                workspace_id,
                parent_id,
                insert_position,
                ..
            } => {
                let created = self.db.create_task(&NewTask {
                    workspace_id,
                    parent_id: Some(parent_id),
                    title: text.to_string(),
                    position: insert_position,
                })?;
                self.reload()?;
                self.select_task_by_id(&created.id);
            }
            InlineTarget::RenameTask {
                task_id,
                prev_title,
            } => {
                if text != prev_title {
                    self.db.rename_task(&task_id, text)?;
                    self.undo_stack.push(UndoAction::RenameTask {
                        task_id: task_id.clone(),
                        prev_title,
                    });
                    self.reload()?;
                    self.select_task_by_id(&task_id);
                }
            }
        }
        Ok(())
    }

    fn delete_selected(&mut self) -> Result<()> {
        match self.focus {
            FocusPane::Workspaces => {
                let Some(ws) = self.current_workspace().cloned() else {
                    return Ok(());
                };
                let regular_count = self
                    .workspaces
                    .iter()
                    .filter(|w| w.kind == WorkspaceKind::Regular)
                    .count();
                if ws.kind == WorkspaceKind::Regular && regular_count <= 1 {
                    self.status_message = Some("Cannot delete last workspace".to_string());
                    return Ok(());
                }
                self.db.soft_delete_workspace(&ws.id)?;
                self.undo_stack.push(UndoAction::DeleteWorkspace {
                    workspace_id: ws.id,
                });
                self.status_message = Some("Deleted (u to undo)".to_string());
                self.reload()?;
            }
            FocusPane::Tasks => {
                let Some(item) = self.current_task().cloned() else {
                    return Ok(());
                };
                self.db.soft_delete_task_subtree(&item.task.id)?;
                self.undo_stack.push(UndoAction::DeleteTask {
                    task_id: item.task.id,
                });
                self.status_message = Some("Deleted (u to undo)".to_string());
                self.reload()?;
            }
        }
        Ok(())
    }

    fn undo_last(&mut self) -> Result<()> {
        let Some(action) = self.undo_stack.pop() else {
            self.status_message = Some("Nothing to undo".to_string());
            return Ok(());
        };

        match action {
            UndoAction::DeleteTask { task_id } => {
                self.db.restore_task_subtree(&task_id)?;
                self.reload()?;
                self.select_task_by_id(&task_id);
            }
            UndoAction::DeleteWorkspace { workspace_id } => {
                self.db.restore_workspace(&workspace_id)?;
                self.reload()?;
                if let Some(idx) = self.workspaces.iter().position(|w| w.id == workspace_id) {
                    self.selected_workspace_idx = idx;
                    self.selected_task_idx = 0;
                    self.reload()?;
                }
            }
            UndoAction::ToggleComplete {
                task_id,
                prev_completed,
            } => {
                self.db.set_task_completed(&task_id, prev_completed)?;
                self.reload()?;
                self.select_task_by_id(&task_id);
            }
            UndoAction::RenameTask {
                task_id,
                prev_title,
            } => {
                self.db.rename_task(&task_id, &prev_title)?;
                self.reload()?;
                self.select_task_by_id(&task_id);
            }
            UndoAction::RenameWorkspace {
                workspace_id,
                prev_name,
            } => {
                self.db.rename_workspace(&workspace_id, &prev_name)?;
                self.reload()?;
            }
            UndoAction::SwapTasks { id_a, id_b } => {
                self.db.swap_task_positions(&id_a, &id_b)?;
                self.reload()?;
                self.select_task_by_id(&id_a);
            }
            UndoAction::SwapWorkspaces { id_a, id_b } => {
                self.db.swap_workspace_positions(&id_a, &id_b)?;
                self.reload()?;
                if let Some(idx) = self.workspaces.iter().position(|w| w.id == id_a) {
                    self.selected_workspace_idx = idx;
                }
            }
            UndoAction::SetPriority {
                task_id,
                prev_priority,
            } => {
                self.db.set_task_priority(&task_id, prev_priority)?;
                self.reload()?;
                self.select_task_by_id(&task_id);
            }
            UndoAction::SetDue {
                task_id,
                prev_due_date,
                prev_due_time,
            } => {
                self.db.set_task_due(
                    &task_id,
                    prev_due_date.as_deref(),
                    prev_due_time.as_deref(),
                )?;
                self.reload()?;
                self.select_task_by_id(&task_id);
            }
            UndoAction::UpdateTaskNotes {
                task_id,
                prev_notes,
            } => {
                self.db.set_task_notes(&task_id, prev_notes.as_deref())?;
                self.reload()?;
                self.select_task_by_id(&task_id);
            }
        }
        Ok(())
    }

    fn move_item_down(&mut self) -> Result<()> {
        self.swap_selected_item(1)
    }

    fn move_item_up(&mut self) -> Result<()> {
        self.swap_selected_item(-1)
    }

    fn swap_selected_item(&mut self, delta: isize) -> Result<()> {
        match self.focus {
            FocusPane::Workspaces => {
                let idx = self.selected_workspace_idx as isize;
                let target = idx + delta;
                if target < 0 || (target as usize) >= self.workspaces.len() {
                    return Ok(());
                }
                let id_a = self.workspaces[idx as usize].id.clone();
                let id_b = self.workspaces[target as usize].id.clone();
                self.db.swap_workspace_positions(&id_a, &id_b)?;
                self.undo_stack
                    .push(UndoAction::SwapWorkspaces { id_a, id_b });
                self.selected_workspace_idx = target as usize;
                self.reload()?;
            }
            FocusPane::Tasks => {
                if self
                    .current_workspace()
                    .is_some_and(|w| w.kind == WorkspaceKind::Daily)
                {
                    self.status_message = Some("Cannot reorder in Daily view".to_string());
                    return Ok(());
                }
                if self.sort != SortMode::Manual {
                    self.status_message = Some("Reorder requires Manual sort".to_string());
                    return Ok(());
                }
                let Some(item) = self.current_task().cloned() else {
                    return Ok(());
                };
                let siblings: Vec<&FlatTaskItem> = self
                    .visible_tasks
                    .iter()
                    .filter(|i| i.task.parent_id == item.task.parent_id)
                    .collect();
                let Some(pos) = siblings.iter().position(|i| i.task.id == item.task.id) else {
                    return Ok(());
                };
                let target = pos as isize + delta;
                if target < 0 || (target as usize) >= siblings.len() {
                    return Ok(());
                }
                let id_a = item.task.id.clone();
                let id_b = siblings[target as usize].task.id.clone();
                self.db.swap_task_positions(&id_a, &id_b)?;
                self.undo_stack.push(UndoAction::SwapTasks {
                    id_a: id_a.clone(),
                    id_b,
                });
                self.reload()?;
                self.select_task_by_id(&id_a);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Priority;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            app.handle_key(key(KeyCode::Char(c))).unwrap();
        }
    }

    #[test]
    fn gg_jumps_to_first_and_gj_resets_pending_g() {
        let db = Database::open_in_memory().unwrap();
        let ws = &db.list_workspaces().unwrap()[0];
        for i in 0..3 {
            db.create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: format!("Task {i}"),
                position: i,
            })
            .unwrap();
        }

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let mut app = App::new_with_today(db, today).unwrap();
        app.handle_key(key(KeyCode::Char('G'))).unwrap();
        assert_eq!(app.selected_task_idx, 2);

        app.handle_key(key(KeyCode::Char('g'))).unwrap();
        assert!(app.pending_g);
        app.handle_key(key(KeyCode::Char('g'))).unwrap();
        assert!(!app.pending_g);
        assert_eq!(app.selected_task_idx, 0);

        // g followed by j resets pending_g and moves down by 1
        app.handle_key(key(KeyCode::Char('g'))).unwrap();
        assert!(app.pending_g);
        app.handle_key(key(KeyCode::Char('j'))).unwrap();
        assert!(!app.pending_g);
        assert_eq!(app.selected_task_idx, 1);

        // RU 'п' + 'п' triggers gg
        app.handle_key(key(KeyCode::Char('п'))).unwrap();
        app.handle_key(key(KeyCode::Char('п'))).unwrap();
        assert_eq!(app.selected_task_idx, 0);
    }

    #[test]
    fn inline_create_and_rename_tasks_and_workspaces() {
        let db = Database::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let mut app = App::new_with_today(db, today).unwrap();

        // Empty Enter cancels creation without writing to DB
        app.handle_key(key(KeyCode::Char('a'))).unwrap();
        assert_eq!(app.mode, Mode::InlineInput);
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.visible_tasks.is_empty());

        // Create root task
        app.handle_key(key(KeyCode::Char('a'))).unwrap();
        type_text(&mut app, "First task");
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.visible_tasks.len(), 1);
        assert_eq!(app.visible_tasks[0].task.title, "First task");

        // Create nested child task with 'A'
        app.handle_key(key(KeyCode::Char('A'))).unwrap();
        type_text(&mut app, "Subtask");
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.visible_tasks.len(), 2);
        assert_eq!(app.visible_tasks[1].depth, 1);
        assert_eq!(app.visible_tasks[1].task.title, "Subtask");

        // Rename subtask with 'r'
        app.handle_key(key(KeyCode::Char('r'))).unwrap();
        app.handle_key(key(KeyCode::Backspace)).unwrap();
        type_text(&mut app, "k 1");
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.visible_tasks[1].task.title, "Subtask 1");

        // Create and rename workspace
        app.handle_key(key(KeyCode::Tab)).unwrap();
        assert_eq!(app.focus, FocusPane::Workspaces);
        app.handle_key(key(KeyCode::Char('ф'))).unwrap(); // RU 'a'
        type_text(&mut app, "Work");
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.workspaces.len(), 3);
        assert_eq!(app.workspaces[2].name, "Work");
    }

    #[test]
    fn delete_blocks_last_workspace_and_undo_reverts_mutations() {
        let db = Database::open_in_memory().unwrap();
        let ws = &db.list_workspaces().unwrap()[0];
        db.create_task(&NewTask {
            workspace_id: ws.id.clone(),
            parent_id: None,
            title: "Task A".into(),
            position: 0,
        })
        .unwrap();
        db.create_task(&NewTask {
            workspace_id: ws.id.clone(),
            parent_id: None,
            title: "Task B".into(),
            position: 1,
        })
        .unwrap();

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let mut app = App::new_with_today(db, today).unwrap();

        // Last workspace cannot be deleted (requires dd)
        app.handle_key(key(KeyCode::Tab)).unwrap();
        app.handle_key(key(KeyCode::Char('d'))).unwrap();
        app.handle_key(key(KeyCode::Char('d'))).unwrap();
        assert_eq!(app.workspaces.len(), 2);
        assert_eq!(
            app.status_message.as_deref(),
            Some("Cannot delete last workspace")
        );

        // Back to Tasks: toggle complete, cycle priority, swap down, single d does not delete, dd deletes
        app.handle_key(key(KeyCode::Tab)).unwrap();
        app.handle_key(key(KeyCode::Char(' '))).unwrap();
        assert!(app.visible_tasks[0].task.is_completed);

        app.handle_key(key(KeyCode::Char('p'))).unwrap();
        assert_eq!(app.visible_tasks[0].task.priority, Priority::Low);

        app.handle_key(key(KeyCode::Char('J'))).unwrap();
        assert_eq!(app.visible_tasks[1].task.title, "Task A");

        // Single d sets pending_d without deleting; j cancels pending_d
        app.handle_key(key(KeyCode::Char('d'))).unwrap();
        assert!(app.pending_d);
        assert_eq!(app.visible_tasks.len(), 2);
        app.handle_key(key(KeyCode::Char('k'))).unwrap();
        assert!(!app.pending_d);
        app.handle_key(key(KeyCode::Char('j'))).unwrap();

        app.handle_key(key(KeyCode::Char('d'))).unwrap();
        app.handle_key(key(KeyCode::Char('d'))).unwrap();
        assert_eq!(app.visible_tasks.len(), 1);
        assert_eq!(app.status_message.as_deref(), Some("Deleted (u to undo)"));

        // Undo delete
        app.handle_key(key(KeyCode::Char('u'))).unwrap();
        assert_eq!(app.visible_tasks.len(), 2);
        assert_eq!(app.visible_tasks[1].task.title, "Task A");

        // Undo swap
        app.handle_key(key(KeyCode::Char('u'))).unwrap();
        assert_eq!(app.visible_tasks[0].task.title, "Task A");

        // Undo priority
        app.handle_key(key(KeyCode::Char('u'))).unwrap();
        assert_eq!(app.visible_tasks[0].task.priority, Priority::None);

        // Undo toggle complete
        app.handle_key(key(KeyCode::Char('u'))).unwrap();
        assert!(!app.visible_tasks[0].task.is_completed);
    }

    #[test]
    fn date_input_prefills_parses_undo_and_reports_invalid_format() {
        let db = Database::open_in_memory().unwrap();
        let ws = &db.list_workspaces().unwrap()[0];
        db.create_task(&NewTask {
            workspace_id: ws.id.clone(),
            parent_id: None,
            title: "Plan trip".into(),
            position: 0,
        })
        .unwrap();

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let mut app = App::new_with_today(db, today).unwrap();

        // Empty Enter on t immediately sets today's date
        app.handle_key(key(KeyCode::Char('t'))).unwrap();
        assert_eq!(app.mode, Mode::DateInput);
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.visible_tasks[0].task.due_date.as_deref(),
            Some("2026-12-09")
        );
        app.handle_key(key(KeyCode::Char('u'))).unwrap();
        assert_eq!(app.visible_tasks[0].task.due_date, None);

        // Invalid date sets status message and stays in DateInput
        app.handle_key(key(KeyCode::Char('t'))).unwrap();
        assert_eq!(app.mode, Mode::DateInput);
        type_text(&mut app, "bad");
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.mode, Mode::DateInput);
        assert_eq!(app.status_message.as_deref(), Some("Invalid date format"));

        // Clear and set valid date "+3d"
        for _ in 0..3 {
            app.handle_key(key(KeyCode::Backspace)).unwrap();
        }
        type_text(&mut app, "+3d");
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.visible_tasks[0].task.due_date.as_deref(),
            Some("2026-12-12")
        );

        // Re-open t: prefilled with "2026-12-12", clear to remove due date, then undo
        app.handle_key(key(KeyCode::Char('t'))).unwrap();
        assert_eq!(app.date_edit.as_ref().unwrap().buffer.text(), "2026-12-12");
        app.handle_key(key(KeyCode::Esc)).unwrap();
        app.handle_key(key(KeyCode::Char('u'))).unwrap();
        assert_eq!(app.visible_tasks[0].task.due_date, None);
    }

    #[test]
    fn filter_sort_toggle_completed_and_search_with_esc_reset() {
        let db = Database::open_in_memory().unwrap();
        let ws = &db.list_workspaces().unwrap()[0];
        let t1 = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Купить молоко".into(),
                position: 0,
            })
            .unwrap();
        db.set_task_due(&t1.id, Some("2026-12-09"), None).unwrap();
        db.set_task_completed(&t1.id, true).unwrap();

        let t2 = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Write report".into(),
                position: 1,
            })
            .unwrap();
        db.set_task_due(&t2.id, Some("2026-12-15"), None).unwrap();
        db.set_task_priority(&t2.id, Priority::High).unwrap();

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let mut app = App::new_with_today(db, today).unwrap();
        assert_eq!(app.visible_tasks.len(), 2);

        // RU 'ю' toggles completed visibility
        app.handle_key(key(KeyCode::Char('ю'))).unwrap();
        assert!(!app.show_completed);
        assert_eq!(app.visible_tasks.len(), 1);
        app.handle_key(key(KeyCode::Char('.'))).unwrap();
        assert!(app.show_completed);
        assert_eq!(app.visible_tasks.len(), 2);

        // Filter cycles All -> TodayAndOverdue -> Scheduled
        app.handle_key(key(KeyCode::Char('f'))).unwrap();
        assert_eq!(app.filter, FilterMode::TodayAndOverdue);
        assert_eq!(app.visible_tasks.len(), 1);
        assert_eq!(app.visible_tasks[0].task.title, "Купить молоко");

        // Search '/' filters case-insensitively (RU and EN), Esc clears search then filter
        app.handle_key(key(KeyCode::Esc)).unwrap();
        assert_eq!(app.filter, FilterMode::All);

        app.handle_key(key(KeyCode::Char('/'))).unwrap();
        assert_eq!(app.mode, Mode::Search);
        type_text(&mut app, "МОЛОКО");
        assert_eq!(app.visible_tasks.len(), 1);
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.mode, Mode::Normal);

        // First Esc clears search, second Esc (after setting filter) resets filter
        app.handle_key(key(KeyCode::Esc)).unwrap();
        assert!(app.search_query.is_empty());
        assert_eq!(app.visible_tasks.len(), 2);

        // Sort cycles Manual -> DueDate -> Priority
        app.handle_key(key(KeyCode::Char('s'))).unwrap();
        assert_eq!(app.sort, SortMode::DueDate);
        app.handle_key(key(KeyCode::Char('s'))).unwrap();
        assert_eq!(app.sort, SortMode::Priority);
        assert_eq!(app.visible_tasks[0].task.title, "Write report");
    }

    #[test]
    fn description_modal_view_edit_save_cancel_and_undo() {
        let db = Database::open_in_memory().unwrap();
        db.init_schema_and_seed().unwrap();
        let mut app = App::new(db).unwrap();

        // Empty task list: Enter does nothing
        assert!(app.visible_tasks.is_empty());
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.mode, Mode::Normal);

        // Add a task
        app.handle_key(key(KeyCode::Char('a'))).unwrap();
        type_text(&mut app, "Task with md");
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.visible_tasks.len(), 1);

        // Enter on task opens DescriptionView
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.mode, Mode::DescriptionView);

        // 'e' enters DescriptionEdit, type multiline text, Esc cancels back to View
        app.handle_key(key(KeyCode::Char('e'))).unwrap();
        assert_eq!(app.mode, Mode::DescriptionEdit);
        type_text(&mut app, "draft");
        app.handle_key(key(KeyCode::Esc)).unwrap();
        assert_eq!(app.mode, Mode::DescriptionView);
        assert_eq!(app.visible_tasks[0].task.notes, None);

        // 'i' enters DescriptionEdit, type multiline markdown, Ctrl+S saves and closes
        app.handle_key(key(KeyCode::Char('i'))).unwrap();
        assert_eq!(app.mode, Mode::DescriptionEdit);
        type_text(&mut app, "# План");
        app.handle_key(key(KeyCode::Enter)).unwrap();
        type_text(&mut app, "- [ ] шаг 1");
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
            .unwrap();
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.visible_tasks[0].task.notes.as_deref(),
            Some("# План\n- [ ] шаг 1")
        );

        // Undo reverts notes back to None
        app.handle_key(key(KeyCode::Char('u'))).unwrap();
        assert_eq!(app.visible_tasks[0].task.notes, None);
    }

    #[test]
    fn reload_preserves_selection_and_shows_pulled_task() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let first = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "First".into(),
                position: 0,
            })
            .unwrap();
        let second = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Second".into(),
                position: 1,
            })
            .unwrap();

        let mut app = App::new(db).unwrap();
        app.select_task_by_id(&second.id);
        assert_eq!(app.current_task().unwrap().task.id, second.id);

        app.db
            .create_task_from_gcal(
                &ws.id,
                "Pulled from GCal",
                None,
                Some("2026-12-10"),
                None,
                60,
                "ev-pulled",
                None,
                "2026-12-09T12:00:00Z",
                "2026-12-09T12:00:00Z",
            )
            .unwrap();

        app.handle_sync_event(SyncEvent::Completed(crate::gcal::sync::SyncStats {
            pushed: 0,
            pulled: 1,
            deleted: 0,
        }))
        .unwrap();

        assert_eq!(app.gcal_status, GcalStatus::Ok);
        assert_eq!(app.visible_tasks.len(), 3);
        assert_eq!(app.current_task().unwrap().task.id, second.id);
        assert_ne!(first.id, second.id);
    }

    #[test]
    fn manual_sync_hotkey_sends_command() {
        let db = Database::open_in_memory().unwrap();
        let mut app = App::new(db).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        app.attach_sync_sender(tx);
        assert_eq!(app.gcal_status, GcalStatus::Idle);

        app.handle_key(key(KeyCode::Char('S'))).unwrap();
        assert_eq!(app.gcal_status, GcalStatus::Syncing);
        assert_eq!(rx.try_recv().unwrap(), SyncCommand::SyncNow);
    }

    #[test]
    fn daily_workspace_aggregates_creates_today_task_and_allows_delete() {
        let db = Database::open_in_memory().unwrap();
        let inbox = db.list_workspaces().unwrap()[0].clone();
        let work = db.create_workspace("Work", 2).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();

        let t1 = db
            .create_task(&NewTask {
                workspace_id: inbox.id.clone(),
                parent_id: None,
                title: "Inbox today".into(),
                position: 0,
            })
            .unwrap();
        db.set_task_due(&t1.id, Some("2026-12-10"), None).unwrap();

        let t2 = db
            .create_task(&NewTask {
                workspace_id: work.id.clone(),
                parent_id: None,
                title: "Work overdue".into(),
                position: 0,
            })
            .unwrap();
        db.set_task_due(&t2.id, Some("2026-12-08"), None).unwrap();

        let mut app = App::new_with_today(db, today).unwrap();
        // Switch to Daily workspace (index 1)
        app.handle_key(key(KeyCode::Tab)).unwrap();
        app.handle_key(key(KeyCode::Char('j'))).unwrap();
        assert_eq!(app.current_workspace().unwrap().kind, WorkspaceKind::Daily);
        assert_eq!(app.visible_tasks.len(), 2);
        assert_eq!(app.visible_tasks[0].task.title, "Inbox today");
        assert_eq!(app.visible_tasks[1].task.title, "Work overdue");

        // Create a task from Daily -> goes into default regular workspace (Inbox) with today's due_date
        app.handle_key(key(KeyCode::Tab)).unwrap();
        app.handle_key(key(KeyCode::Char('a'))).unwrap();
        type_text(&mut app, "Daily added");
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert_eq!(app.visible_tasks.len(), 3);
        let added = app
            .visible_tasks
            .iter()
            .find(|i| i.task.title == "Daily added")
            .unwrap();
        assert_eq!(added.task.workspace_id, inbox.id);
        assert_eq!(added.task.due_date.as_deref(), Some("2026-12-10"));

        // Deleting Daily workspace is allowed even if it's the only Daily workspace
        app.handle_key(key(KeyCode::Tab)).unwrap();
        app.handle_key(key(KeyCode::Char('d'))).unwrap();
        app.handle_key(key(KeyCode::Char('d'))).unwrap();
        assert!(!app
            .workspaces
            .iter()
            .any(|w| w.kind == WorkspaceKind::Daily));

        // Re-create Daily workspace via A in Workspaces pane, then configure via c
        app.handle_key(key(KeyCode::Char('A'))).unwrap();
        app.handle_key(key(KeyCode::Enter)).unwrap();
        assert!(app
            .workspaces
            .iter()
            .any(|w| w.kind == WorkspaceKind::Daily));
        assert_eq!(app.current_workspace().unwrap().kind, WorkspaceKind::Daily);

        app.handle_key(key(KeyCode::Char('c'))).unwrap();
        assert_eq!(app.mode, Mode::DailyConfig);
        // Toggle include_overdue (row 0)
        app.handle_key(key(KeyCode::Char(' '))).unwrap();
        assert!(
            !app.current_workspace()
                .unwrap()
                .config
                .as_ref()
                .unwrap()
                .include_overdue
        );
        // Close modal
        app.handle_key(key(KeyCode::Esc)).unwrap();
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn set_gcal_target_workspace_hotkey_updates_config_and_rejects_daily() {
        let db = Database::open_in_memory().unwrap();
        let work = db.create_workspace("Work", 2).unwrap();
        let mut app = App::new(db).unwrap();

        let tmp = std::env::temp_dir().join(format!(
            "voyage_doit_test_gcal_{}.json",
            uuid::Uuid::new_v4()
        ));
        let cfg = GcalConfig {
            enabled: true,
            ..Default::default()
        };
        cfg.save(&tmp).unwrap();
        app.attach_gcal_config(tmp.clone()).unwrap();

        // Focus Workspaces -> move to Daily (index 1), pressing 'C' should be rejected
        app.handle_key(key(KeyCode::Tab)).unwrap();
        app.handle_key(key(KeyCode::Char('j'))).unwrap();
        app.handle_key(key(KeyCode::Char('C'))).unwrap();
        assert_eq!(
            app.status_message.as_deref(),
            Some("Select a regular workspace for Google Calendar")
        );

        // Move to Work (index 2), pressing 'C' updates gcal.json
        app.handle_key(key(KeyCode::Char('j'))).unwrap();
        app.handle_key(key(KeyCode::Char('C'))).unwrap();
        assert_eq!(
            app.gcal_target_workspace_id.as_deref(),
            Some(work.id.as_str())
        );
        let reloaded = GcalConfig::load_optional(&tmp).unwrap().unwrap();
        assert_eq!(reloaded.workspace_id.as_deref(), Some(work.id.as_str()));
        let _ = std::fs::remove_file(&tmp);
    }
}
