use anyhow::Result;
use chrono::{Local, NaiveDate};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::db::Database;
use crate::models::{FilterMode, FocusPane, Mode, SortMode, Task, Workspace};
use crate::tree::{build_visible_tasks, FlatTaskItem};

pub struct App {
    pub db: Database,
    pub workspaces: Vec<Workspace>,
    pub selected_workspace_idx: usize,
    pub all_active_tasks: Vec<Task>,
    pub workspace_tasks: Vec<Task>,
    pub visible_tasks: Vec<FlatTaskItem>,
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
        };
        app.reload()?;
        Ok(app)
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
                match key.code {
                    KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => {
                        self.mode = Mode::Normal;
                    }
                    _ => {}
                }
                Ok(())
            }
            Mode::Normal => self.handle_normal_key(key),
            _ => Ok(()),
        }
    }

    fn handle_normal_key(&mut self, key: KeyEvent) -> Result<()> {
        self.status_message = None;

        match key.code {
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
            _ => {}
        }
        Ok(())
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
}
