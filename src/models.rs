/// Task priority level stored in SQLite as 0..=3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Priority {
    #[default]
    None = 0,
    Low = 1,
    Medium = 2,
    High = 3,
}

impl Priority {
    /// Converts a raw SQLite integer to `Priority`, clamping unknown values to `None`.
    pub fn from_i32(value: i32) -> Self {
        match value {
            1 => Self::Low,
            2 => Self::Medium,
            3 => Self::High,
            _ => Self::None,
        }
    }

    pub fn as_i32(self) -> i32 {
        self as i32
    }

    /// Cycles priority: None -> Low -> Medium -> High -> None.
    pub fn next(self) -> Self {
        match self {
            Self::None => Self::Low,
            Self::Low => Self::Medium,
            Self::Medium => Self::High,
            Self::High => Self::None,
        }
    }

    /// Returns the compact TUI marker (`!`, `!!`, `!!!`).
    pub fn marker(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Low => "!",
            Self::Medium => "!!",
            Self::High => "!!!",
        }
    }
}

/// A top-level task workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub position: i64,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

/// A task or nested subtask stored in SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    pub workspace_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub notes: Option<String>,
    pub is_completed: bool,
    pub priority: Priority,
    pub position: i64,
    pub due_date: Option<String>,
    pub due_time: Option<String>,
    pub duration_minutes: i64,
    pub is_collapsed: bool,
    pub gcal_event_id: Option<String>,
    pub gcal_recurring_event_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub last_synced_at: Option<String>,
    pub deleted_at: Option<String>,
}

/// Parameters required to insert a new task.
#[derive(Debug, Clone)]
pub struct NewTask {
    pub workspace_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub position: i64,
}

/// Active application input/interaction mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    InlineInput,
    DateInput,
    Search,
    Help,
    DescriptionView,
    DescriptionEdit,
}

/// Currently focused pane in the 2-pane layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusPane {
    Workspaces,
    #[default]
    Tasks,
}

/// Active task filter mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterMode {
    #[default]
    All,
    TodayAndOverdue,
    Scheduled,
}

impl FilterMode {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::TodayAndOverdue,
            Self::TodayAndOverdue => Self::Scheduled,
            Self::Scheduled => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::TodayAndOverdue => "Today & Overdue",
            Self::Scheduled => "Scheduled",
        }
    }
}

/// Active task sort mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortMode {
    #[default]
    Manual,
    DueDate,
    Priority,
}

impl SortMode {
    pub fn next(self) -> Self {
        match self {
            Self::Manual => Self::DueDate,
            Self::DueDate => Self::Priority,
            Self::Priority => Self::Manual,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::DueDate => "Due Date",
            Self::Priority => "Priority",
        }
    }
}
