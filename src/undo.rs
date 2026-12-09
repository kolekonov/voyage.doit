use std::collections::VecDeque;

use crate::models::Priority;

pub const DEFAULT_UNDO_CAPACITY: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoAction {
    DeleteTask {
        task_id: String,
    },
    DeleteWorkspace {
        workspace_id: String,
    },
    ToggleComplete {
        task_id: String,
        prev_completed: bool,
    },
    RenameTask {
        task_id: String,
        prev_title: String,
    },
    RenameWorkspace {
        workspace_id: String,
        prev_name: String,
    },
    SwapTasks {
        id_a: String,
        id_b: String,
    },
    SwapWorkspaces {
        id_a: String,
        id_b: String,
    },
    SetPriority {
        task_id: String,
        prev_priority: Priority,
    },
    SetDue {
        task_id: String,
        prev_due_date: Option<String>,
        prev_due_time: Option<String>,
    },
    UpdateTaskNotes {
        task_id: String,
        prev_notes: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct UndoStack {
    actions: VecDeque<UndoAction>,
    capacity: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(DEFAULT_UNDO_CAPACITY)
    }
}

impl UndoStack {
    pub fn new(capacity: usize) -> Self {
        Self {
            actions: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    pub fn push(&mut self, action: UndoAction) {
        if self.capacity == 0 {
            return;
        }
        if self.actions.len() == self.capacity {
            self.actions.pop_front();
        }
        self.actions.push_back(action);
    }

    pub fn pop(&mut self) -> Option<UndoAction> {
        self.actions.pop_back()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.actions.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_stack_evicts_oldest_beyond_capacity() {
        let mut stack = UndoStack::new(DEFAULT_UNDO_CAPACITY);
        for i in 0..60 {
            stack.push(UndoAction::RenameTask {
                task_id: format!("id-{i}"),
                prev_title: format!("title-{i}"),
            });
        }
        assert_eq!(stack.len(), 50);

        let top = stack.pop().unwrap();
        assert_eq!(
            top,
            UndoAction::RenameTask {
                task_id: "id-59".into(),
                prev_title: "title-59".into(),
            }
        );

        let mut remaining = Vec::new();
        while let Some(a) = stack.pop() {
            remaining.push(a);
        }
        assert_eq!(remaining.len(), 49);
        assert_eq!(
            remaining.last().unwrap(),
            &UndoAction::RenameTask {
                task_id: "id-10".into(),
                prev_title: "title-10".into(),
            }
        );
    }
}
