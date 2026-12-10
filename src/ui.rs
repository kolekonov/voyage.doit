use chrono::NaiveDate;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::{App, DescriptionModalState, InlineTarget};
use crate::date::{classify_due_date, DueStatus};
use crate::markdown::render_markdown;
use crate::models::{FocusPane, Mode, Priority, WorkspaceKind};
use crate::tree::{
    daily_workspace_active_count, selected_task_breadcrumb, workspace_active_count,
    workspace_completion_counts, DailyRow, FlatTaskItem,
};

const FOCUSED_BORDER: Color = Color::Rgb(122, 162, 247);
const UNFOCUSED_BORDER: Color = Color::DarkGray;
const SELECTED_BG: Color = Color::Rgb(41, 46, 66);

pub fn render(frame: &mut Frame, app: &App) {
    let root_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(frame.area());

    let main_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(24), Constraint::Percentage(76)])
        .split(root_chunks[0]);

    render_workspaces(frame, app, main_chunks[0]);
    render_tasks(frame, app, main_chunks[1]);
    render_status_bar(frame, app, root_chunks[1]);

    if app.mode == Mode::Help {
        render_help_modal(frame, frame.area());
    } else if matches!(app.mode, Mode::DescriptionView | Mode::DescriptionEdit) {
        render_description_modal(frame, app, frame.area());
    } else if app.mode == Mode::DailyConfig {
        render_daily_config_modal(frame, app, frame.area());
    }
}

fn render_workspaces(frame: &mut Frame, app: &App, area: Rect) {
    let border_color = if app.focus == FocusPane::Workspaces {
        FOCUSED_BORDER
    } else {
        UNFOCUSED_BORDER
    };

    let block = Block::default()
        .title(" Workspaces ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color));

    let inner_width = area.width.saturating_sub(2) as usize;
    let inline_edit = app
        .inline_edit
        .as_ref()
        .filter(|_| app.mode == Mode::InlineInput);

    let mut items: Vec<ListItem> = app
        .workspaces
        .iter()
        .map(|ws| {
            let count = if ws.kind == WorkspaceKind::Daily {
                let cfg = ws.config.clone().unwrap_or_default();
                daily_workspace_active_count(
                    &app.all_active_tasks,
                    &app.workspaces,
                    &cfg,
                    app.today,
                )
            } else {
                workspace_active_count(&app.all_active_tasks, &ws.id)
            };
            let count_str = count.to_string();
            let base_name = match inline_edit.map(|e| (&e.target, &e.buffer)) {
                Some((InlineTarget::RenameWorkspace { workspace_id, .. }, buf))
                    if workspace_id == &ws.id =>
                {
                    buf.render_with_cursor('▏')
                }
                _ => ws.name.clone(),
            };
            let is_gcal_target = app.gcal_target_workspace_id.as_deref() == Some(ws.id.as_str());
            let display_name = match (ws.kind, is_gcal_target) {
                (WorkspaceKind::Daily, _) => format!("◈ {base_name}"),
                (WorkspaceKind::Regular, true) => format!("{base_name} [G]"),
                (WorkspaceKind::Regular, false) => base_name,
            };
            let left = format!(" {display_name}");
            let pad = inner_width.saturating_sub(left.chars().count() + count_str.len() + 1);
            let line = Line::from(vec![
                Span::raw(left),
                Span::raw(" ".repeat(pad)),
                Span::styled(
                    format!("{count_str} "),
                    Style::default().fg(Color::DarkGray),
                ),
            ]);
            ListItem::new(line)
        })
        .collect();

    let mut selected_idx = if app.workspaces.is_empty() {
        None
    } else {
        Some(app.selected_workspace_idx)
    };

    if let Some(edit) = inline_edit {
        if matches!(
            edit.target,
            InlineTarget::CreateWorkspace | InlineTarget::CreateDailyWorkspace
        ) {
            let prefix = if matches!(edit.target, InlineTarget::CreateDailyWorkspace) {
                "◈ "
            } else {
                ""
            };
            let line = Line::from(Span::raw(format!(
                " {prefix}{}",
                edit.buffer.render_with_cursor('▏')
            )));
            items.push(ListItem::new(line));
            selected_idx = Some(items.len() - 1);
        }
    }

    let mut state = ListState::default();
    state.select(selected_idx);

    let list = List::new(items).block(block).highlight_style(
        Style::default()
            .bg(SELECTED_BG)
            .add_modifier(Modifier::BOLD),
    );

    frame.render_stateful_widget(list, area, &mut state);
}

fn render_tasks(frame: &mut Frame, app: &App, area: Rect) {
    let border_color = if app.focus == FocusPane::Tasks {
        FOCUSED_BORDER
    } else {
        UNFOCUSED_BORDER
    };

    let ws_name = app
        .current_workspace()
        .map(|w| w.name.as_str())
        .unwrap_or("Tasks");
    let search_badge = if app.search_query.is_empty() {
        String::new()
    } else {
        format!("[/{}] ", app.search_query)
    };
    let right_title = format!(
        " {search_badge}[Filter: {}] [Sort: {}] ",
        app.filter.label(),
        app.sort.label()
    );

    let block = Block::default()
        .title(Line::from(format!(" {ws_name} ")).left_aligned())
        .title(
            Line::from(Span::styled(
                right_title,
                Style::default().fg(Color::DarkGray),
            ))
            .right_aligned(),
        )
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color));

    let inner_width = area.width.saturating_sub(2) as usize;
    let inline_edit = app
        .inline_edit
        .as_ref()
        .filter(|_| app.mode == Mode::InlineInput);

    let is_daily = app
        .current_workspace()
        .is_some_and(|w| w.kind == WorkspaceKind::Daily);

    let (mut items, mut selected_idx) = if is_daily {
        let mut rows = Vec::new();
        let mut selected_visual = None;
        for row in &app.daily_rows {
            match row {
                DailyRow::SectionHeader(title) => {
                    rows.push(ListItem::new(Line::from(Span::styled(
                        format!(" ── {title} ──"),
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ))));
                }
                DailyRow::WorkspaceHeader(name) => {
                    rows.push(ListItem::new(Line::from(Span::styled(
                        format!("  ▸ {name}"),
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD),
                    ))));
                }
                DailyRow::Task(idx) => {
                    if *idx == app.selected_task_idx {
                        selected_visual = Some(rows.len());
                    }
                    let item = &app.visible_tasks[*idx];
                    let title_override = match inline_edit.map(|e| (&e.target, &e.buffer)) {
                        Some((InlineTarget::RenameTask { task_id, .. }, buf))
                            if task_id == &item.task.id =>
                        {
                            Some(buf.render_with_cursor('▏'))
                        }
                        _ => None,
                    };
                    rows.push(render_task_row(
                        item,
                        inner_width,
                        app.today,
                        title_override.as_deref(),
                    ));
                }
            }
        }
        (rows, selected_visual)
    } else {
        let list_items: Vec<ListItem> = app
            .visible_tasks
            .iter()
            .map(|item| {
                let title_override = match inline_edit.map(|e| (&e.target, &e.buffer)) {
                    Some((InlineTarget::RenameTask { task_id, .. }, buf))
                        if task_id == &item.task.id =>
                    {
                        Some(buf.render_with_cursor('▏'))
                    }
                    _ => None,
                };
                render_task_row(item, inner_width, app.today, title_override.as_deref())
            })
            .collect();
        let sel = if app.visible_tasks.is_empty() {
            None
        } else {
            Some(app.selected_task_idx)
        };
        (list_items, sel)
    };

    if let Some(edit) = inline_edit {
        match &edit.target {
            InlineTarget::CreateSiblingTask {
                depth,
                after_visible_idx,
                ..
            } => {
                let insert_idx = if is_daily {
                    items.len()
                } else {
                    after_visible_idx
                        .map(|i| i + 1)
                        .unwrap_or(0)
                        .min(items.len())
                };
                items.insert(
                    insert_idx,
                    render_inline_new_task_row(*depth, &edit.buffer.render_with_cursor('▏')),
                );
                selected_idx = Some(insert_idx);
            }
            InlineTarget::CreateChildTask {
                depth,
                after_visible_idx,
                ..
            } => {
                let insert_idx = if is_daily {
                    selected_idx.map(|i| i + 1).unwrap_or(items.len())
                } else {
                    (after_visible_idx + 1).min(items.len())
                };
                items.insert(
                    insert_idx,
                    render_inline_new_task_row(*depth, &edit.buffer.render_with_cursor('▏')),
                );
                selected_idx = Some(insert_idx);
            }
            _ => {}
        }
    }

    let mut state = ListState::default();
    state.select(selected_idx);

    let list = List::new(items).block(block).highlight_style(
        Style::default()
            .bg(SELECTED_BG)
            .add_modifier(Modifier::BOLD),
    );

    frame.render_stateful_widget(list, area, &mut state);
}

fn render_inline_new_task_row(depth: usize, text_with_cursor: &str) -> ListItem<'static> {
    let indent = "  ".repeat(depth);
    ListItem::new(Line::from(format!(" {indent}  [ ] {text_with_cursor}")))
}

fn render_task_row(
    item: &FlatTaskItem,
    inner_width: usize,
    today: NaiveDate,
    title_override: Option<&str>,
) -> ListItem<'static> {
    let task = &item.task;
    let title = title_override.unwrap_or(&task.title);
    let indent = "  ".repeat(item.depth);
    let arrow = if item.has_children {
        if task.is_collapsed {
            "▸ "
        } else {
            "▾ "
        }
    } else {
        "  "
    };
    let checkbox = if task.is_completed { "[x] " } else { "[ ] " };
    let priority = match task.priority {
        Priority::None => String::new(),
        p => format!("{} ", p.marker()),
    };
    let breadcrumb = item.parent_breadcrumb.as_deref().unwrap_or("");

    let due_str = match (&task.due_date, &task.due_time) {
        (Some(d), Some(t)) => format!("{d} {t}"),
        (Some(d), None) => d.clone(),
        _ => String::new(),
    };

    let has_notes = task.notes.as_deref().is_some_and(|s| !s.trim().is_empty());
    let notes_badge = if has_notes { " ≡" } else { "" };
    let is_recurring = task.gcal_recurring_event_id.is_some();
    let recurring_badge = if is_recurring { " ↻" } else { "" };

    let left_len = 1
        + indent.chars().count()
        + arrow.chars().count()
        + checkbox.chars().count()
        + priority.chars().count()
        + breadcrumb.chars().count()
        + title.chars().count()
        + notes_badge.chars().count()
        + recurring_badge.chars().count();
    let due_len = if due_str.is_empty() {
        0
    } else {
        due_str.chars().count() + 1
    };
    let pad = inner_width.saturating_sub(left_len + due_len);

    let title_style = if task.is_completed {
        Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::CROSSED_OUT)
    } else {
        Style::default()
    };

    let priority_color = match task.priority {
        Priority::High => Color::Red,
        Priority::Medium => Color::Yellow,
        Priority::Low => Color::Cyan,
        Priority::None => Color::Reset,
    };

    let mut spans = vec![
        Span::raw(format!(" {indent}{arrow}{checkbox}")),
        Span::styled(priority, Style::default().fg(priority_color)),
    ];
    if !breadcrumb.is_empty() {
        spans.push(Span::styled(
            breadcrumb.to_string(),
            Style::default().fg(Color::DarkGray),
        ));
    }
    spans.push(Span::styled(title.to_string(), title_style));
    if has_notes {
        spans.push(Span::styled(notes_badge, Style::default().fg(Color::Cyan)));
    }
    if is_recurring {
        spans.push(Span::styled(
            recurring_badge,
            Style::default().fg(Color::Magenta),
        ));
    }

    if !due_str.is_empty() {
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(
            format!("{due_str} "),
            Style::default().fg(due_badge_color(task.due_date.as_deref(), today)),
        ));
    }

    ListItem::new(Line::from(spans))
}

fn due_badge_color(due_date: Option<&str>, today: NaiveDate) -> Color {
    match classify_due_date(due_date, today) {
        DueStatus::Overdue => Color::Red,
        DueStatus::Today => Color::Green,
        DueStatus::Future => Color::Yellow,
        DueStatus::None => Color::DarkGray,
    }
}

fn render_status_bar(frame: &mut Frame, app: &App, area: Rect) {
    let (pill_text, pill_bg) = match app.mode {
        Mode::Normal => (" NORMAL ", FOCUSED_BORDER),
        Mode::InlineInput => (" INSERT ", Color::Green),
        Mode::DateInput => (" DATE ", Color::Yellow),
        Mode::Search => (" SEARCH ", Color::Magenta),
        Mode::Help => (" HELP ", Color::Cyan),
        Mode::DescriptionView => (" NOTES ", Color::Cyan),
        Mode::DescriptionEdit => (" EDIT NOTES ", Color::Green),
        Mode::DailyConfig => (" DAILY CFG ", Color::Cyan),
    };

    let (center_spans, center_len): (Vec<Span>, usize) = match app.mode {
        Mode::DateInput => {
            let (raw_text, cursor_text) = app
                .date_edit
                .as_ref()
                .map(|e| (e.buffer.text(), e.buffer.render_with_cursor('▏')))
                .unwrap_or_default();
            let prefix = format!(" Due: {cursor_text}");
            let mut spans = vec![Span::styled(
                prefix.clone(),
                Style::default().fg(Color::Gray),
            )];
            let mut len = prefix.chars().count();

            if raw_text.is_empty() {
                let placeholder = "tod, tom, +3d, 15, YYYY-MM-DD HH:MM, - clear";
                len += placeholder.chars().count();
                spans.push(Span::styled(
                    placeholder,
                    Style::default().fg(Color::DarkGray),
                ));
            }
            if let Some(msg) = &app.status_message {
                let err = format!("  ({msg})");
                len += err.chars().count();
                spans.push(Span::styled(err, Style::default().fg(Color::Red)));
            }
            spans.push(Span::raw(" "));
            len += 1;
            (spans, len)
        }
        Mode::Search => {
            let text = format!(" /{} ", app.search_buffer.render_with_cursor('▏'));
            let len = text.chars().count();
            (
                vec![Span::styled(text, Style::default().fg(Color::Gray))],
                len,
            )
        }
        _ => {
            let text = if let Some(msg) = &app.status_message {
                format!(" {msg} ")
            } else if let Some(ws) = app.current_workspace() {
                if let Some(task_item) = app.current_task() {
                    format!(
                        " {} ",
                        selected_task_breadcrumb(
                            &ws.name,
                            &app.workspace_tasks,
                            &task_item.task.id
                        )
                    )
                } else {
                    format!(" {} ", ws.name)
                }
            } else {
                String::new()
            };
            let len = text.chars().count();
            (
                vec![Span::styled(text, Style::default().fg(Color::Gray))],
                len,
            )
        }
    };

    let (done, total) = app
        .current_workspace()
        .map(|ws| workspace_completion_counts(&app.workspace_tasks, &ws.id))
        .unwrap_or((0, 0));
    let gcal_badge = app
        .gcal_status
        .label()
        .map(|l| format!(" {l} "))
        .unwrap_or_default();
    let right_text = format!("{gcal_badge} {done}/{total} done  ? help ");

    let used = pill_text.chars().count() + center_len + right_text.chars().count();
    let pad = (area.width as usize).saturating_sub(used);

    let mut line_spans = vec![Span::styled(
        pill_text,
        Style::default()
            .fg(Color::Black)
            .bg(pill_bg)
            .add_modifier(Modifier::BOLD),
    )];
    line_spans.extend(center_spans);
    line_spans.push(Span::raw(" ".repeat(pad)));
    line_spans.push(Span::styled(
        right_text,
        Style::default().fg(Color::DarkGray),
    ));

    let line = Line::from(line_spans);

    frame.render_widget(Paragraph::new(line), area);
}

fn render_help_modal(frame: &mut Frame, area: Rect) {
    let popup = centered_rect(64, 70, area);
    frame.render_widget(Clear, popup);

    let lines = vec![
        Line::from(" j / k, Up / Down    Move cursor"),
        Line::from(" gg / G              Jump to first / last"),
        Line::from(" h / l, Left / Right Collapse / expand or switch pane"),
        Line::from(" Tab                 Switch pane"),
        Line::from(" Space               Toggle completed"),
        Line::from(" Enter               Open task description (Markdown)"),
        Line::from(" a / A               Add item / Daily ws (in Workspaces) or subtask"),
        Line::from(" c                   Configure Daily workspace (in Workspaces)"),
        Line::from(" C                   Set Google Calendar target workspace (in Workspaces)"),
        Line::from(" r / dd / u          Rename / Delete / Undo"),
        Line::from(" J / K               Move item down / up"),
        Line::from(" t / p               Due date / Cycle priority"),
        Line::from(" . / f / s           Toggle done / Filter / Sort"),
        Line::from(" S                   Sync Google Calendar now"),
        Line::from(" / / ? / Esc         Search / Help / Reset"),
        Line::from(" q / Ctrl+c          Quit"),
    ];

    let block = Block::default()
        .title(" Keybindings (Esc or ? to close) ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(FOCUSED_BORDER));

    frame.render_widget(Paragraph::new(lines).block(block), popup);
}

fn render_daily_config_modal(frame: &mut Frame, app: &App, area: Rect) {
    let Some(modal) = &app.daily_config_modal else {
        return;
    };

    let popup = centered_rect(64, 70, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(format!(
            " Daily Config: {} (Space/Enter: toggle, Esc: close) ",
            modal.workspace_name
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(FOCUSED_BORDER));

    let regular_workspaces: Vec<_> = app
        .workspaces
        .iter()
        .filter(|w| w.kind == WorkspaceKind::Regular)
        .collect();

    let default_ws_name = modal
        .config
        .default_workspace_id
        .as_deref()
        .and_then(|id| regular_workspaces.iter().find(|w| w.id == id))
        .map(|w| w.name.as_str())
        .unwrap_or("Auto (first regular)");

    let mut rows: Vec<ListItem> = vec![
        ListItem::new(Line::from(format!(
            " Include overdue:   {}",
            if modal.config.include_overdue {
                "Yes"
            } else {
                "No"
            }
        ))),
        ListItem::new(Line::from(format!(
            " Show completed:    {}",
            if modal.config.show_completed {
                "Yes"
            } else {
                "No"
            }
        ))),
        ListItem::new(Line::from(format!(" Default workspace: {default_ws_name}"))),
    ];

    for ws in regular_workspaces {
        let included = !modal.config.excluded_workspace_ids.contains(&ws.id);
        let mark = if included { "[x]" } else { "[ ]" };
        rows.push(ListItem::new(Line::from(format!(
            " {mark} Include workspace: {}",
            ws.name
        ))));
    }

    let mut state = ListState::default();
    state.select(Some(modal.selected_row));

    let list = List::new(rows).block(block).highlight_style(
        Style::default()
            .bg(SELECTED_BG)
            .add_modifier(Modifier::BOLD),
    );
    frame.render_stateful_widget(list, popup, &mut state);
}

fn render_description_modal(frame: &mut Frame, app: &App, area: Rect) {
    let Some(modal) = &app.description_modal else {
        return;
    };

    let popup = centered_rect(76, 76, area);
    frame.render_widget(Clear, popup);

    let is_edit = app.mode == Mode::DescriptionEdit;
    let border_color = if is_edit {
        Color::Green
    } else {
        FOCUSED_BORDER
    };
    let mode_label = if is_edit { " [Edit] " } else { "" };
    let title = format!(" {}{} ", modal.task_title, mode_label);

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    if inner.height < 2 || inner.width < 4 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(inner);

    if is_edit {
        render_description_editor(frame, modal, chunks[0]);
        let footer = Paragraph::new(Line::from(Span::styled(
            " Ctrl+S: сохранить | Esc: отмена",
            Style::default().fg(Color::DarkGray),
        )));
        frame.render_widget(footer, chunks[1]);
    } else {
        render_description_view(frame, modal, chunks[0]);
        let footer = Paragraph::new(Line::from(Span::styled(
            " e/i: редактировать | j/k: скролл | Esc/q: закрыть",
            Style::default().fg(Color::DarkGray),
        )));
        frame.render_widget(footer, chunks[1]);
    }
}

fn render_description_view(frame: &mut Frame, modal: &DescriptionModalState, area: Rect) {
    let content = modal.prev_notes.as_deref().filter(|s| !s.trim().is_empty());

    let Some(md) = content else {
        let placeholder = Paragraph::new(Line::from(Span::styled(
            " Нет описания. Нажмите e или i для редактирования.",
            Style::default().fg(Color::DarkGray),
        )))
        .wrap(Wrap { trim: false });
        frame.render_widget(placeholder, area);
        return;
    };

    let lines = render_markdown(md);
    let max_scroll = lines.len().saturating_sub(area.height as usize) as u16;
    let scroll = modal.scroll_offset.min(max_scroll);

    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((scroll, 0));
    frame.render_widget(paragraph, area);
}

fn render_description_editor(frame: &mut Frame, modal: &DescriptionModalState, area: Rect) {
    let lines = modal.editor.lines();
    let (cursor_row, cursor_col) = modal.editor.cursor();
    let height = area.height as usize;
    let scroll_top = if cursor_row >= height {
        cursor_row + 1 - height
    } else {
        0
    };

    let visible_lines: Vec<Line<'static>> = lines
        .iter()
        .enumerate()
        .skip(scroll_top)
        .take(height)
        .map(|(idx, line)| {
            if idx == cursor_row {
                let byte_idx = line
                    .char_indices()
                    .nth(cursor_col)
                    .map(|(i, _)| i)
                    .unwrap_or(line.len());
                let mut rendered = String::with_capacity(line.len() + '▏'.len_utf8());
                rendered.push_str(&line[..byte_idx]);
                rendered.push('▏');
                rendered.push_str(&line[byte_idx..]);
                Line::from(rendered)
            } else {
                Line::from(line.clone())
            }
        })
        .collect();

    frame.render_widget(Paragraph::new(visible_lines), area);
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::models::NewTask;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
        let buf = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn renders_workspaces_tasks_and_status_bar() {
        let db = Database::open_in_memory().unwrap();
        let ws = &db.list_workspaces().unwrap()[0];
        let t1 = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Write tests".into(),
                position: 0,
            })
            .unwrap();
        db.set_task_completed(&t1.id, true).unwrap();
        db.create_task(&NewTask {
            workspace_id: ws.id.clone(),
            parent_id: None,
            title: "Ship MVP".into(),
            position: 1,
        })
        .unwrap();

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let app = App::new_with_today(db, today).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();

        let text = buffer_text(&terminal);
        assert!(text.contains("Workspaces"));
        assert!(text.contains("Inbox"));
        assert!(text.contains("[Filter: All] [Sort: Manual]"));
        assert!(text.contains("NORMAL"));
        assert!(text.contains("1/2 done"));
        assert!(text.contains("Write tests"));
        assert!(text.contains("Ship MVP"));
    }

    #[test]
    fn help_mode_renders_modal_popup() {
        let db = Database::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let mut app = App::new_with_today(db, today).unwrap();
        app.handle_key(key(KeyCode::Char('?'))).unwrap();
        assert_eq!(app.mode, Mode::Help);

        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("Keybindings"));
        assert!(text.contains("Toggle completed"));
    }

    #[test]
    fn basic_navigation_tab_and_collapse_expand() {
        let db = Database::open_in_memory().unwrap();
        let ws = &db.list_workspaces().unwrap()[0];
        let root = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Parent".into(),
                position: 0,
            })
            .unwrap();
        db.create_task(&NewTask {
            workspace_id: ws.id.clone(),
            parent_id: Some(root.id.clone()),
            title: "Child".into(),
            position: 0,
        })
        .unwrap();
        db.create_task(&NewTask {
            workspace_id: ws.id.clone(),
            parent_id: None,
            title: "Second".into(),
            position: 1,
        })
        .unwrap();

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let mut app = App::new_with_today(db, today).unwrap();
        assert_eq!(app.visible_tasks.len(), 3);
        assert_eq!(app.selected_task_idx, 0);

        // j moves down, G jumps to last, k moves up
        app.handle_key(key(KeyCode::Char('j'))).unwrap();
        assert_eq!(app.selected_task_idx, 1);
        app.handle_key(key(KeyCode::Char('G'))).unwrap();
        assert_eq!(app.selected_task_idx, 2);
        app.handle_key(key(KeyCode::Char('k'))).unwrap();
        assert_eq!(app.selected_task_idx, 1);

        // h from child moves to parent; h again collapses parent; h again focuses Workspaces
        app.handle_key(key(KeyCode::Char('h'))).unwrap();
        assert_eq!(app.selected_task_idx, 0);
        app.handle_key(key(KeyCode::Char('h'))).unwrap();
        assert_eq!(app.visible_tasks.len(), 2);
        app.handle_key(key(KeyCode::Char('h'))).unwrap();
        assert_eq!(app.focus, FocusPane::Workspaces);

        // l focuses Tasks; l expands parent; l moves to first child
        app.handle_key(key(KeyCode::Char('l'))).unwrap();
        assert_eq!(app.focus, FocusPane::Tasks);
        app.handle_key(key(KeyCode::Char('l'))).unwrap();
        assert_eq!(app.visible_tasks.len(), 3);
        app.handle_key(key(KeyCode::Char('l'))).unwrap();
        assert_eq!(app.selected_task_idx, 1);

        // Tab switches pane
        app.handle_key(key(KeyCode::Tab)).unwrap();
        assert_eq!(app.focus, FocusPane::Workspaces);
    }

    #[test]
    fn renders_inline_date_and_search_modes_with_cursor() {
        let db = Database::open_in_memory().unwrap();
        let ws = &db.list_workspaces().unwrap()[0];
        db.create_task(&NewTask {
            workspace_id: ws.id.clone(),
            parent_id: None,
            title: "Alpha".into(),
            position: 0,
        })
        .unwrap();

        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let mut app = App::new_with_today(db, today).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();

        // InlineInput
        app.handle_key(key(KeyCode::Char('a'))).unwrap();
        app.handle_key(key(KeyCode::Char('B'))).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("INSERT"));
        assert!(text.contains("B▏"));
        app.handle_key(key(KeyCode::Esc)).unwrap();

        // DateInput shows placeholder when empty, and error on invalid input
        app.handle_key(key(KeyCode::Char('t'))).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("DATE"));
        assert!(text.contains("Due: ▏tod, tom, +3d"));

        app.handle_key(key(KeyCode::Char('x'))).unwrap();
        app.handle_key(key(KeyCode::Enter)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("DATE"));
        assert!(text.contains("Due: x▏"));
        assert!(text.contains("Invalid date format"));
        app.handle_key(key(KeyCode::Esc)).unwrap();

        // Search
        app.handle_key(key(KeyCode::Char('/'))).unwrap();
        app.handle_key(key(KeyCode::Char('A'))).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("SEARCH"));
        assert!(text.contains("/A▏"));
    }

    #[test]
    fn task_with_notes_shows_indicator_and_description_modal_renders_markdown_and_editor() {
        let db = Database::open_in_memory().unwrap();
        db.init_schema_and_seed().unwrap();
        let mut app = App::new(db).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();

        // Add task
        app.handle_key(key(KeyCode::Char('a'))).unwrap();
        for ch in "Задача с описанием".chars() {
            app.handle_key(key(KeyCode::Char(ch))).unwrap();
        }
        app.handle_key(key(KeyCode::Enter)).unwrap();

        // Empty description placeholder
        app.handle_key(key(KeyCode::Enter)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let empty_view = buffer_text(&terminal);
        assert!(empty_view.contains("Нет описания"));
        assert!(empty_view.contains("e/i"));

        // Switch to editor, type markdown, save with Ctrl+S
        app.handle_key(key(KeyCode::Char('e'))).unwrap();
        for ch in "# Заголовок".chars() {
            app.handle_key(key(KeyCode::Char(ch))).unwrap();
        }
        app.handle_key(key(KeyCode::Enter)).unwrap();
        for ch in "- [ ] шаг".chars() {
            app.handle_key(key(KeyCode::Char(ch))).unwrap();
        }
        terminal.draw(|f| render(f, &app)).unwrap();
        let edit_text = buffer_text(&terminal);
        assert!(edit_text.contains("EDIT NOTES"));
        assert!(edit_text.contains("Ctrl+S"));
        assert!(edit_text.contains("- [ ] шаг▏"));

        app.handle_key(crossterm::event::KeyEvent::new(
            KeyCode::Char('s'),
            crossterm::event::KeyModifiers::CONTROL,
        ))
        .unwrap();

        // Task list now shows '≡' indicator
        terminal.draw(|f| render(f, &app)).unwrap();
        let list_text = buffer_text(&terminal);
        assert!(list_text.contains("≡"));

        // Reopen modal in view mode and check rendered markdown
        app.handle_key(key(KeyCode::Enter)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let md_view = buffer_text(&terminal);
        assert!(md_view.contains("Заголовок"));
        assert!(md_view.contains("☐ шаг"));
    }

    #[test]
    fn recurring_task_shows_indicator() {
        let db = Database::open_in_memory().unwrap();
        let mut app = App::new(db).unwrap();
        let ws_id = app.current_workspace().unwrap().id.clone();
        app.db
            .create_task_from_gcal(
                &ws_id,
                "День рождения",
                None,
                Some("2027-09-28"),
                None,
                60,
                "bday_2027",
                Some("bday"),
                "2026-12-09T10:00:00Z",
                "2026-12-09T10:00:00Z",
            )
            .unwrap();
        app.reload().unwrap();

        let backend = TestBackend::new(80, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("День рождения"));
        assert!(text.contains('↻'));
    }

    #[test]
    fn daily_workspace_renders_sections_and_config_modal() {
        let db = Database::open_in_memory().unwrap();
        let inbox = db.list_workspaces().unwrap()[0].clone();
        let today = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let t = db
            .create_task(&NewTask {
                workspace_id: inbox.id.clone(),
                parent_id: None,
                title: "Сегодняшняя задача".into(),
                position: 0,
            })
            .unwrap();
        db.set_task_due(&t.id, Some("2026-12-10"), None).unwrap();

        let mut app = App::new_with_today(db, today).unwrap();
        app.handle_key(key(KeyCode::Tab)).unwrap();
        app.handle_key(key(KeyCode::Char('j'))).unwrap();

        let backend = TestBackend::new(80, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("◈ Daily"));
        assert!(text.contains("── Today ──"));
        assert!(text.contains("▸ Inbox"));
        assert!(text.contains("Сегодняшняя задача"));

        app.handle_key(key(KeyCode::Char('c'))).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let modal_text = buffer_text(&terminal);
        assert!(modal_text.contains("Daily Config: Daily"));
        assert!(modal_text.contains("Include overdue:"));
        assert!(modal_text.contains("Default workspace:"));
    }
}
