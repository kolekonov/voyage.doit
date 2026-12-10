use std::collections::HashMap;

use chrono::NaiveDate;

use crate::models::{DailyConfig, FilterMode, SortMode, Task, Workspace, WorkspaceKind};

/// A task flattened for TUI list rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatTaskItem {
    pub task: Task,
    pub depth: usize,
    pub has_children: bool,
    pub parent_breadcrumb: Option<String>,
}

/// Visual row in the Daily workspace view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DailyRow {
    SectionHeader(&'static str),
    WorkspaceHeader(String),
    Task(usize),
}

/// Builds the list of visible tasks, switching to flat view when filter/sort/search is active.
pub fn build_visible_tasks(
    tasks: &[Task],
    filter: FilterMode,
    sort: SortMode,
    search_query: &str,
    show_completed: bool,
    today: NaiveDate,
) -> Vec<FlatTaskItem> {
    let query = search_query.trim().to_lowercase();
    let is_flat = filter != FilterMode::All || sort != SortMode::Manual || !query.is_empty();

    if is_flat {
        build_flat_items(tasks, filter, sort, &query, show_completed, today)
    } else {
        build_tree_items(tasks, show_completed)
    }
}

fn build_tree_items(tasks: &[Task], show_completed: bool) -> Vec<FlatTaskItem> {
    let mut children_map: HashMap<Option<&str>, Vec<&Task>> = HashMap::new();
    for task in tasks {
        if !show_completed && task.is_completed {
            continue;
        }
        children_map
            .entry(task.parent_id.as_deref())
            .or_default()
            .push(task);
    }

    for group in children_map.values_mut() {
        group.sort_by(|a, b| {
            a.position
                .cmp(&b.position)
                .then_with(|| a.created_at.cmp(&b.created_at))
        });
    }

    let mut out = Vec::new();
    append_tree_level(None, 0, &children_map, &mut out);
    out
}

fn append_tree_level(
    parent_id: Option<&str>,
    depth: usize,
    children_map: &HashMap<Option<&str>, Vec<&Task>>,
    out: &mut Vec<FlatTaskItem>,
) {
    let Some(siblings) = children_map.get(&parent_id) else {
        return;
    };

    for &task in siblings {
        let has_children = children_map
            .get(&Some(task.id.as_str()))
            .is_some_and(|c| !c.is_empty());

        out.push(FlatTaskItem {
            task: task.clone(),
            depth,
            has_children,
            parent_breadcrumb: None,
        });

        if has_children && !task.is_collapsed {
            append_tree_level(Some(task.id.as_str()), depth + 1, children_map, out);
        }
    }
}

fn build_flat_items(
    tasks: &[Task],
    filter: FilterMode,
    sort: SortMode,
    query_lower: &str,
    show_completed: bool,
    today: NaiveDate,
) -> Vec<FlatTaskItem> {
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();

    let mut matched: Vec<&Task> = tasks
        .iter()
        .filter(|t| {
            if !show_completed && t.is_completed {
                return false;
            }
            if !matches_filter(t, filter, today) {
                return false;
            }
            if !query_lower.is_empty() && !t.title.to_lowercase().contains(query_lower) {
                return false;
            }
            true
        })
        .collect();

    sort_task_refs(&mut matched, sort);

    matched
        .into_iter()
        .map(|task| FlatTaskItem {
            parent_breadcrumb: flat_parent_breadcrumb(task, &by_id),
            task: task.clone(),
            depth: 0,
            has_children: false,
        })
        .collect()
}

fn sort_task_refs(matched: &mut [&Task], sort: SortMode) {
    match sort {
        SortMode::Manual => matched.sort_by(|a, b| {
            a.position
                .cmp(&b.position)
                .then_with(|| a.created_at.cmp(&b.created_at))
        }),
        SortMode::DueDate => matched.sort_by(|a, b| due_sort_key(a).cmp(&due_sort_key(b))),
        SortMode::Priority => matched.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.position.cmp(&b.position))
        }),
    }
}

/// Builds flattened tasks and grouped rows (`Today` then `Overdue`, grouped by workspace)
/// for a Daily smart workspace.
pub fn build_daily_view(
    tasks: &[Task],
    workspaces: &[Workspace],
    config: &DailyConfig,
    sort: SortMode,
    search_query: &str,
    today: NaiveDate,
) -> (Vec<FlatTaskItem>, Vec<DailyRow>) {
    let query_lower = search_query.trim().to_lowercase();
    let today_str = today.format("%Y-%m-%d").to_string();
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();

    let included_workspaces: Vec<&Workspace> = workspaces
        .iter()
        .filter(|w| {
            w.kind == WorkspaceKind::Regular && !config.excluded_workspace_ids.contains(&w.id)
        })
        .collect();

    let mut items = Vec::new();
    let mut rows = Vec::new();

    append_daily_section(
        "Today",
        &included_workspaces,
        tasks,
        &by_id,
        sort,
        &query_lower,
        |t| {
            (config.show_completed || !t.is_completed)
                && t.due_date.as_deref() == Some(today_str.as_str())
        },
        &mut items,
        &mut rows,
    );

    if config.include_overdue {
        append_daily_section(
            "Overdue",
            &included_workspaces,
            tasks,
            &by_id,
            sort,
            &query_lower,
            |t| {
                !t.is_completed
                    && t.due_date
                        .as_deref()
                        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                        .is_some_and(|d| d < today)
            },
            &mut items,
            &mut rows,
        );
    }

    (items, rows)
}

#[allow(clippy::too_many_arguments)]
fn append_daily_section<F>(
    section_title: &'static str,
    workspaces: &[&Workspace],
    tasks: &[Task],
    by_id: &HashMap<&str, &Task>,
    sort: SortMode,
    query_lower: &str,
    predicate: F,
    items: &mut Vec<FlatTaskItem>,
    rows: &mut Vec<DailyRow>,
) where
    F: Fn(&Task) -> bool,
{
    let mut section_started = false;
    for ws in workspaces {
        let mut group: Vec<&Task> = tasks
            .iter()
            .filter(|t| {
                t.workspace_id == ws.id
                    && predicate(t)
                    && (query_lower.is_empty()
                        || t.title.to_lowercase().contains(query_lower)
                        || t.notes
                            .as_deref()
                            .is_some_and(|n| n.to_lowercase().contains(query_lower)))
            })
            .collect();

        if group.is_empty() {
            continue;
        }

        sort_task_refs(&mut group, sort);

        if !section_started {
            rows.push(DailyRow::SectionHeader(section_title));
            section_started = true;
        }
        rows.push(DailyRow::WorkspaceHeader(ws.name.clone()));
        for task in group {
            let idx = items.len();
            items.push(FlatTaskItem {
                parent_breadcrumb: flat_parent_breadcrumb(task, by_id),
                task: task.clone(),
                depth: 0,
                has_children: false,
            });
            rows.push(DailyRow::Task(idx));
        }
    }
}

/// Counts incomplete tasks matching a Daily workspace's configuration.
pub fn daily_workspace_active_count(
    tasks: &[Task],
    workspaces: &[Workspace],
    config: &DailyConfig,
    today: NaiveDate,
) -> usize {
    let today_str = today.format("%Y-%m-%d").to_string();
    tasks
        .iter()
        .filter(|t| {
            if t.is_completed {
                return false;
            }
            let ws_included = workspaces.iter().any(|w| {
                w.id == t.workspace_id
                    && w.kind == WorkspaceKind::Regular
                    && !config.excluded_workspace_ids.contains(&w.id)
            });
            if !ws_included {
                return false;
            }
            if t.due_date.as_deref() == Some(today_str.as_str()) {
                return true;
            }
            config.include_overdue
                && t.due_date
                    .as_deref()
                    .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                    .is_some_and(|d| d < today)
        })
        .count()
}

fn due_sort_key(t: &Task) -> (bool, &str, &str, i64) {
    (
        t.due_date.is_none(),
        t.due_date.as_deref().unwrap_or(""),
        t.due_time.as_deref().unwrap_or("99:99"),
        t.position,
    )
}

fn matches_filter(task: &Task, filter: FilterMode, today: NaiveDate) -> bool {
    match filter {
        FilterMode::All => true,
        FilterMode::Scheduled => task.due_date.is_some(),
        FilterMode::TodayAndOverdue => task
            .due_date
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            .is_some_and(|d| d <= today),
    }
}

fn flat_parent_breadcrumb(task: &Task, by_id: &HashMap<&str, &Task>) -> Option<String> {
    let mut ancestors = Vec::new();
    let mut cur = task.parent_id.as_deref();
    while let Some(pid) = cur {
        if let Some(parent) = by_id.get(pid) {
            ancestors.push(parent.title.as_str());
            cur = parent.parent_id.as_deref();
        } else {
            break;
        }
    }
    if ancestors.is_empty() {
        return None;
    }
    ancestors.reverse();
    Some(format!("{} › ", ancestors.join(" › ")))
}

/// Counts incomplete active tasks belonging to `workspace_id`.
pub fn workspace_active_count(tasks: &[Task], workspace_id: &str) -> usize {
    tasks
        .iter()
        .filter(|t| t.workspace_id == workspace_id && t.deleted_at.is_none() && !t.is_completed)
        .count()
}

/// Returns `(completed, total)` active tasks for `workspace_id`.
pub fn workspace_completion_counts(tasks: &[Task], workspace_id: &str) -> (usize, usize) {
    let mut done = 0;
    let mut total = 0;
    for t in tasks {
        if t.workspace_id == workspace_id && t.deleted_at.is_none() {
            total += 1;
            if t.is_completed {
                done += 1;
            }
        }
    }
    (done, total)
}

/// Builds `"Workspace / Parent / Task"` breadcrumb for the bottom status bar.
pub fn selected_task_breadcrumb(
    workspace_name: &str,
    tasks: &[Task],
    selected_task_id: &str,
) -> String {
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut chain = Vec::new();
    let mut cur = Some(selected_task_id);
    while let Some(id) = cur {
        if let Some(task) = by_id.get(id) {
            chain.push(task.title.as_str());
            cur = task.parent_id.as_deref();
        } else {
            break;
        }
    }
    chain.reverse();
    if chain.is_empty() {
        workspace_name.to_string()
    } else {
        format!("{workspace_name} / {}", chain.join(" / "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Priority;

    fn make_task(id: &str, parent_id: Option<&str>, title: &str, pos: i64) -> Task {
        Task {
            id: id.to_string(),
            workspace_id: "ws-1".to_string(),
            parent_id: parent_id.map(str::to_string),
            title: title.to_string(),
            notes: None,
            is_completed: false,
            priority: Priority::None,
            position: pos,
            due_date: None,
            due_time: None,
            duration_minutes: 60,
            is_collapsed: false,
            gcal_event_id: None,
            gcal_recurring_event_id: None,
            created_at: "2026-12-09T00:00:00Z".to_string(),
            updated_at: "2026-12-09T00:00:00Z".to_string(),
            last_synced_at: None,
            deleted_at: None,
        }
    }

    #[test]
    fn dfs_tree_expands_depths_and_has_children() {
        let root = make_task("1", None, "Root", 0);
        let child = make_task("2", Some("1"), "Child", 0);
        let grandchild = make_task("3", Some("2"), "Grandchild", 0);
        let sibling = make_task("4", None, "Sibling", 1);

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let items = build_visible_tasks(
            &[sibling, grandchild, child, root],
            FilterMode::All,
            SortMode::Manual,
            "",
            true,
            today,
        );

        let ids: Vec<(&str, usize, bool)> = items
            .iter()
            .map(|i| (i.task.id.as_str(), i.depth, i.has_children))
            .collect();
        assert_eq!(
            ids,
            vec![
                ("1", 0, true),
                ("2", 1, true),
                ("3", 2, false),
                ("4", 0, false),
            ]
        );
    }

    #[test]
    fn collapsed_root_hides_descendants_in_tree_mode() {
        let mut root = make_task("1", None, "Root", 0);
        root.is_collapsed = true;
        let child = make_task("2", Some("1"), "Child", 0);

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let items = build_visible_tasks(
            &[root, child],
            FilterMode::All,
            SortMode::Manual,
            "",
            true,
            today,
        );

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].task.id, "1");
        assert!(items[0].has_children);
    }

    #[test]
    fn hiding_completed_excludes_completed_parent_and_children() {
        let mut root = make_task("1", None, "Done Root", 0);
        root.is_completed = true;
        let child = make_task("2", Some("1"), "Child", 0);
        let active = make_task("3", None, "Active", 1);

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let items = build_visible_tasks(
            &[root, child, active],
            FilterMode::All,
            SortMode::Manual,
            "",
            false,
            today,
        );

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].task.id, "3");
    }

    #[test]
    fn flat_mode_shows_matching_subtask_even_when_parent_collapsed() {
        let mut root = make_task("1", None, "Root", 0);
        root.is_collapsed = true;
        let child = make_task("2", Some("1"), "Child", 0);
        let mut grandchild = make_task("3", Some("2"), "Buy milk", 0);
        grandchild.due_date = Some("2026-12-09".to_string());

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();

        let search_items = build_visible_tasks(
            &[root.clone(), child.clone(), grandchild.clone()],
            FilterMode::All,
            SortMode::Manual,
            "milk",
            true,
            today,
        );
        assert_eq!(search_items.len(), 1);
        assert_eq!(search_items[0].task.id, "3");
        assert_eq!(
            search_items[0].parent_breadcrumb.as_deref(),
            Some("Root › Child › ")
        );

        let filter_items = build_visible_tasks(
            &[root, child, grandchild],
            FilterMode::TodayAndOverdue,
            SortMode::Manual,
            "",
            true,
            today,
        );
        assert_eq!(filter_items.len(), 1);
        assert_eq!(filter_items[0].task.id, "3");
    }

    #[test]
    fn counts_and_breadcrumb_are_accurate() {
        let mut t1 = make_task("1", None, "Root", 0);
        t1.is_completed = true;
        let t2 = make_task("2", Some("1"), "Child", 0);
        let mut other_ws = make_task("3", None, "Other", 0);
        other_ws.workspace_id = "ws-2".to_string();

        let all = vec![t1, t2, other_ws];
        assert_eq!(workspace_active_count(&all, "ws-1"), 1);
        assert_eq!(workspace_completion_counts(&all, "ws-1"), (1, 2));
        assert_eq!(
            selected_task_breadcrumb("Inbox", &all[..2], "2"),
            "Inbox / Root / Child"
        );
    }

    #[test]
    fn build_daily_view_groups_today_then_overdue_and_respects_config() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let ws_inbox = Workspace {
            id: "ws-1".into(),
            name: "Inbox".into(),
            position: 0,
            kind: WorkspaceKind::Regular,
            config: None,
            created_at: String::new(),
            updated_at: String::new(),
            deleted_at: None,
        };
        let ws_work = Workspace {
            id: "ws-2".into(),
            name: "Work".into(),
            position: 1,
            kind: WorkspaceKind::Regular,
            config: None,
            created_at: String::new(),
            updated_at: String::new(),
            deleted_at: None,
        };
        let ws_daily = Workspace {
            id: "ws-d".into(),
            name: "Daily".into(),
            position: 2,
            kind: WorkspaceKind::Daily,
            config: Some(DailyConfig::default()),
            created_at: String::new(),
            updated_at: String::new(),
            deleted_at: None,
        };

        let mut t_today_inbox = make_task("1", None, "Today inbox", 0);
        t_today_inbox.due_date = Some("2026-12-10".into());

        let mut t_overdue_work = make_task("2", None, "Overdue work", 0);
        t_overdue_work.workspace_id = "ws-2".into();
        t_overdue_work.due_date = Some("2026-12-08".into());

        let mut t_future = make_task("3", None, "Future", 1);
        t_future.due_date = Some("2026-12-12".into());

        let tasks = vec![t_today_inbox, t_overdue_work, t_future];
        let workspaces = vec![ws_inbox, ws_work, ws_daily];

        let (items, rows) = build_daily_view(
            &tasks,
            &workspaces,
            &DailyConfig::default(),
            SortMode::Manual,
            "",
            today,
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].task.title, "Today inbox");
        assert_eq!(items[1].task.title, "Overdue work");
        assert_eq!(
            rows,
            vec![
                DailyRow::SectionHeader("Today"),
                DailyRow::WorkspaceHeader("Inbox".into()),
                DailyRow::Task(0),
                DailyRow::SectionHeader("Overdue"),
                DailyRow::WorkspaceHeader("Work".into()),
                DailyRow::Task(1),
            ]
        );

        let no_overdue_cfg = DailyConfig {
            include_overdue: false,
            excluded_workspace_ids: vec!["ws-1".into()],
            ..Default::default()
        };
        let (items2, rows2) = build_daily_view(
            &tasks,
            &workspaces,
            &no_overdue_cfg,
            SortMode::Manual,
            "",
            today,
        );
        assert!(items2.is_empty());
        assert!(rows2.is_empty());
    }
}
