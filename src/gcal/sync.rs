use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};

use crate::db::Database;
use crate::gcal::client::{CalendarApi, GCalDateTime, GCalEvent, ListEventsError};
use crate::gcal::config::GcalConfig;
use crate::models::{Task, WorkspaceKind};

const GCAL_SYNC_HORIZON_DAYS: i64 = 365;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncStats {
    pub pushed: usize,
    pub pulled: usize,
    pub deleted: usize,
}

impl SyncStats {
    pub fn has_changes(self) -> bool {
        self.pushed + self.pulled + self.deleted > 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulledTaskFields {
    pub title: String,
    pub notes: Option<String>,
    pub due_date: Option<String>,
    pub due_time: Option<String>,
    pub duration_minutes: i64,
}

/// Converts a local `Task` with a `due_date` into a Google Calendar event payload.
pub fn task_to_gcal_event(task: &Task) -> Result<GCalEvent> {
    let due_date = task
        .due_date
        .as_deref()
        .context("cannot convert task without due_date to GCalEvent")?;

    let (start, end) = match task.due_time.as_deref() {
        Some(time_str) => {
            let ndt =
                NaiveDateTime::parse_from_str(&format!("{due_date} {time_str}"), "%Y-%m-%d %H:%M")
                    .with_context(|| {
                        format!("invalid task due_date/due_time: {due_date} {time_str}")
                    })?;
            let start_dt = Local
                .from_local_datetime(&ndt)
                .earliest()
                .context("failed to resolve local datetime")?;
            let end_dt = start_dt + Duration::minutes(task.duration_minutes.max(15));
            (
                GCalDateTime {
                    date: None,
                    date_time: Some(start_dt.to_rfc3339()),
                    time_zone: None,
                },
                GCalDateTime {
                    date: None,
                    date_time: Some(end_dt.to_rfc3339()),
                    time_zone: None,
                },
            )
        }
        None => {
            let start_date = NaiveDate::parse_from_str(due_date, "%Y-%m-%d")
                .with_context(|| format!("invalid task due_date: {due_date}"))?;
            let end_date = start_date + Duration::days(1);
            (
                GCalDateTime {
                    date: Some(start_date.format("%Y-%m-%d").to_string()),
                    date_time: None,
                    time_zone: None,
                },
                GCalDateTime {
                    date: Some(end_date.format("%Y-%m-%d").to_string()),
                    date_time: None,
                    time_zone: None,
                },
            )
        }
    };

    Ok(GCalEvent {
        id: task.gcal_event_id.clone(),
        status: None,
        summary: Some(task.title.clone()),
        description: Some(task.notes.clone().unwrap_or_default()),
        updated: None,
        start: Some(start),
        end: Some(end),
        recurring_event_id: None,
    })
}

/// Extracts task fields from a Google Calendar event.
pub fn gcal_event_to_task_fields(event: &GCalEvent) -> Result<PulledTaskFields> {
    let title = event
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("(Без названия)")
        .to_string();

    let notes = event
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let start = event
        .start
        .as_ref()
        .context("GCalEvent missing start field")?;

    let (due_date, due_time, duration_minutes) = if let Some(dt_str) = start.date_time.as_deref() {
        let start_dt = DateTime::parse_from_rfc3339(dt_str)
            .with_context(|| format!("invalid GCal start.dateTime: {dt_str}"))?;
        let local_start = start_dt.with_timezone(&Local);
        let duration = event
            .end
            .as_ref()
            .and_then(|e| e.date_time.as_deref())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|end_dt| (end_dt - start_dt).num_minutes().max(15))
            .unwrap_or(60);

        (
            Some(local_start.format("%Y-%m-%d").to_string()),
            Some(local_start.format("%H:%M").to_string()),
            duration,
        )
    } else if let Some(d_str) = start.date.as_deref() {
        NaiveDate::parse_from_str(d_str, "%Y-%m-%d")
            .with_context(|| format!("invalid GCal start.date: {d_str}"))?;
        (Some(d_str.to_string()), None, 60)
    } else {
        anyhow::bail!("GCalEvent start has neither date nor dateTime");
    };

    Ok(PulledTaskFields {
        title,
        notes,
        due_date,
        due_time,
        duration_minutes,
    })
}

/// Executes one full bidirectional sync cycle: push deletes -> push upserts -> pull remote changes.
pub fn sync_once(
    db: &Database,
    api: &dyn CalendarApi,
    config: &mut GcalConfig,
) -> Result<SyncStats> {
    let mut stats = SyncStats::default();
    let calendar_id = config.calendar_id.clone();

    // 1. Push local deletions and cleared due dates.
    for task in db.list_tasks_pending_gcal_delete()? {
        // Never delete recurring events from Google Calendar when deleting/clearing locally.
        if task.gcal_recurring_event_id.is_none() {
            if let Some(event_id) = task.gcal_event_id.as_deref() {
                api.delete_event(&calendar_id, event_id)?;
            }
        }
        if task.deleted_at.is_some() {
            db.hard_delete_task(&task.id)?;
        } else {
            db.clear_task_gcal_link(&task.id)?;
        }
        stats.deleted += 1;
    }

    // 2. Push local creations and updates.
    for task in db.list_tasks_pending_gcal_push()? {
        let payload = task_to_gcal_event(&task)?;
        let now = Utc::now().to_rfc3339();
        if let Some(event_id) = task.gcal_event_id.as_deref() {
            api.patch_event(&calendar_id, event_id, &payload)?;
            db.mark_task_gcal_synced(&task.id, event_id, &now)?;
        } else {
            let created = api.insert_event(&calendar_id, &payload)?;
            let new_event_id = created
                .id
                .context("Google Calendar insert_event returned no event id")?;
            db.mark_task_gcal_synced(&task.id, &new_event_id, &now)?;
        }
        stats.pushed += 1;
    }

    // 3. Pull remote events (using syncToken when available, or bounded window on initial sync).
    let (today_start, horizon_end) = sync_window_rfc3339();
    let list_res = match api.list_events(
        &calendar_id,
        config.sync_token.as_deref(),
        Some(&today_start),
        Some(&horizon_end),
    ) {
        Ok(res) => res,
        Err(ListEventsError::SyncTokenExpired) => {
            config.sync_token = None;
            api.list_events(&calendar_id, None, Some(&today_start), Some(&horizon_end))
                .map_err(|e| anyhow::anyhow!("{e}"))?
        }
        Err(ListEventsError::Other(err)) => return Err(err),
    };

    let target_ws_id = resolve_target_workspace_id(db, config)?;

    for event in list_res.items {
        let Some(event_id) = event.id.as_deref() else {
            continue;
        };

        if event.status.as_deref() == Some("cancelled") {
            if let Some(existing) = db.find_task_by_gcal_event_id(event_id)? {
                db.soft_delete_and_unlink_gcal_task(&existing.id)?;
                stats.deleted += 1;
            }
            continue;
        }

        if event.start.is_none() {
            continue;
        }

        let fields = gcal_event_to_task_fields(&event)?;
        let ev_updated = event
            .updated
            .clone()
            .unwrap_or_else(|| Utc::now().to_rfc3339());
        let now = Utc::now().to_rfc3339();

        if let Some(existing) = db.find_task_by_gcal_event_id(event_id)? {
            if existing.is_completed {
                continue;
            }
            if is_remote_newer(&ev_updated, &existing.updated_at)
                && fields_differ(&existing, &fields)
            {
                db.update_task_from_gcal(
                    &existing.id,
                    &fields.title,
                    fields.notes.as_deref(),
                    fields.due_date.as_deref(),
                    fields.due_time.as_deref(),
                    fields.duration_minutes,
                    event.recurring_event_id.as_deref(),
                    &ev_updated,
                    &now,
                )?;
                stats.pulled += 1;
            }
        } else if let Some(recurring_id) = event.recurring_event_id.as_deref() {
            if let Some(active) = db.find_active_task_by_gcal_recurring_id(recurring_id)? {
                if is_earlier_schedule(
                    fields.due_date.as_deref(),
                    fields.due_time.as_deref(),
                    active.due_date.as_deref(),
                    active.due_time.as_deref(),
                ) {
                    db.switch_task_gcal_event(
                        &active.id,
                        event_id,
                        &fields.title,
                        fields.notes.as_deref(),
                        fields.due_date.as_deref(),
                        fields.due_time.as_deref(),
                        fields.duration_minutes,
                        Some(recurring_id),
                        &ev_updated,
                        &now,
                    )?;
                    stats.pulled += 1;
                }
            } else {
                db.create_task_from_gcal(
                    &target_ws_id,
                    &fields.title,
                    fields.notes.as_deref(),
                    fields.due_date.as_deref(),
                    fields.due_time.as_deref(),
                    fields.duration_minutes,
                    event_id,
                    Some(recurring_id),
                    &ev_updated,
                    &now,
                )?;
                stats.pulled += 1;
            }
        } else {
            db.create_task_from_gcal(
                &target_ws_id,
                &fields.title,
                fields.notes.as_deref(),
                fields.due_date.as_deref(),
                fields.due_time.as_deref(),
                fields.duration_minutes,
                event_id,
                None,
                &ev_updated,
                &now,
            )?;
            stats.pulled += 1;
        }
    }

    // 4. For completed recurring tasks without an active instance, fetch the next upcoming one.
    stats.pulled += pull_next_recurring_instances(
        db,
        api,
        &calendar_id,
        &target_ws_id,
        &today_start,
        &horizon_end,
    )?;

    if let Some(next_token) = list_res.next_sync_token {
        config.sync_token = Some(next_token);
    }
    config.last_sync_at = Some(Utc::now().to_rfc3339());
    Ok(stats)
}

pub fn resolve_target_workspace_id(db: &Database, config: &GcalConfig) -> Result<String> {
    let regular_workspaces: Vec<_> = db
        .list_workspaces()?
        .into_iter()
        .filter(|w| w.kind == WorkspaceKind::Regular)
        .collect();
    if let Some(configured) = config.workspace_id.as_deref() {
        if regular_workspaces.iter().any(|w| w.id == configured) {
            return Ok(configured.to_string());
        }
    }
    regular_workspaces
        .into_iter()
        .next()
        .map(|w| w.id)
        .context("no active regular workspace found")
}

fn sync_window_rfc3339() -> (String, String) {
    let today = Local::now().date_naive();
    let start_ndt = today.and_hms_opt(0, 0, 0).expect("valid midnight");
    let end_ndt = (today + Duration::days(GCAL_SYNC_HORIZON_DAYS))
        .and_hms_opt(23, 59, 59)
        .expect("valid end of day");
    let start = Local
        .from_local_datetime(&start_ndt)
        .earliest()
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_else(|| Utc::now().to_rfc3339());
    let end = Local
        .from_local_datetime(&end_ndt)
        .earliest()
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_else(|| (Utc::now() + Duration::days(GCAL_SYNC_HORIZON_DAYS)).to_rfc3339());
    (start, end)
}

fn is_earlier_schedule(
    new_date: Option<&str>,
    new_time: Option<&str>,
    cur_date: Option<&str>,
    cur_time: Option<&str>,
) -> bool {
    match (new_date, cur_date) {
        (Some(nd), Some(cd)) => {
            (nd, new_time.unwrap_or("00:00")) < (cd, cur_time.unwrap_or("00:00"))
        }
        (Some(_), None) => true,
        _ => false,
    }
}

fn pull_next_recurring_instances(
    db: &Database,
    api: &dyn CalendarApi,
    calendar_id: &str,
    workspace_id: &str,
    today_start: &str,
    horizon_end: &str,
) -> Result<usize> {
    let mut pulled = 0;
    for recurring_id in db.list_completed_recurring_ids_without_active()? {
        let instances = api.list_instances(
            calendar_id,
            &recurring_id,
            Some(today_start),
            Some(horizon_end),
        )?;
        let mut best: Option<(GCalEvent, PulledTaskFields)> = None;
        for ev in instances.items {
            if ev.status.as_deref() == Some("cancelled") || ev.start.is_none() {
                continue;
            }
            let Some(ev_id) = ev.id.as_deref() else {
                continue;
            };
            if db.find_task_by_gcal_event_id(ev_id)?.is_some() {
                continue;
            }
            let fields = gcal_event_to_task_fields(&ev)?;
            let is_better = match &best {
                None => true,
                Some((_, cur_fields)) => is_earlier_schedule(
                    fields.due_date.as_deref(),
                    fields.due_time.as_deref(),
                    cur_fields.due_date.as_deref(),
                    cur_fields.due_time.as_deref(),
                ),
            };
            if is_better {
                best = Some((ev, fields));
            }
        }
        if let Some((ev, fields)) = best {
            let ev_id = ev.id.as_deref().expect("checked above");
            let ev_updated = ev
                .updated
                .clone()
                .unwrap_or_else(|| Utc::now().to_rfc3339());
            let now = Utc::now().to_rfc3339();
            db.create_task_from_gcal(
                workspace_id,
                &fields.title,
                fields.notes.as_deref(),
                fields.due_date.as_deref(),
                fields.due_time.as_deref(),
                fields.duration_minutes,
                ev_id,
                Some(&recurring_id),
                &ev_updated,
                &now,
            )?;
            pulled += 1;
        }
    }
    Ok(pulled)
}

fn is_remote_newer(remote_updated: &str, local_updated: &str) -> bool {
    match (
        DateTime::parse_from_rfc3339(remote_updated),
        DateTime::parse_from_rfc3339(local_updated),
    ) {
        (Ok(r), Ok(l)) => r > l,
        _ => remote_updated > local_updated,
    }
}

fn fields_differ(task: &Task, fields: &PulledTaskFields) -> bool {
    task.title != fields.title
        || task.notes != fields.notes
        || task.due_date != fields.due_date
        || task.due_time != fields.due_time
        || task.duration_minutes != fields.duration_minutes
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::gcal::client::ListEventsResult;
    use crate::models::NewTask;

    type ListCallArgs = (Option<String>, Option<String>, Option<String>);

    struct MockCalendarApi {
        inserted: RefCell<Vec<GCalEvent>>,
        patched: RefCell<Vec<(String, GCalEvent)>>,
        deleted: RefCell<Vec<String>>,
        list_calls: RefCell<Vec<ListCallArgs>>,
        list_responses: RefCell<Vec<std::result::Result<ListEventsResult, ListEventsError>>>,
        instances_responses: RefCell<Vec<ListEventsResult>>,
        next_id: RefCell<usize>,
    }

    impl MockCalendarApi {
        fn new() -> Self {
            Self {
                inserted: RefCell::new(Vec::new()),
                patched: RefCell::new(Vec::new()),
                deleted: RefCell::new(Vec::new()),
                list_calls: RefCell::new(Vec::new()),
                list_responses: RefCell::new(Vec::new()),
                instances_responses: RefCell::new(Vec::new()),
                next_id: RefCell::new(1),
            }
        }

        fn push_list_response(&self, res: std::result::Result<ListEventsResult, ListEventsError>) {
            self.list_responses.borrow_mut().push(res);
        }

        fn push_instances_response(&self, res: ListEventsResult) {
            self.instances_responses.borrow_mut().push(res);
        }
    }

    impl CalendarApi for MockCalendarApi {
        fn list_events(
            &self,
            _calendar_id: &str,
            sync_token: Option<&str>,
            time_min: Option<&str>,
            time_max: Option<&str>,
        ) -> std::result::Result<ListEventsResult, ListEventsError> {
            self.list_calls.borrow_mut().push((
                sync_token.map(ToString::to_string),
                time_min.map(ToString::to_string),
                time_max.map(ToString::to_string),
            ));
            let mut list = self.list_responses.borrow_mut();
            if list.is_empty() {
                Ok(ListEventsResult {
                    items: Vec::new(),
                    next_sync_token: Some("tok-default".into()),
                })
            } else {
                list.remove(0)
            }
        }

        fn list_instances(
            &self,
            _calendar_id: &str,
            _recurring_event_id: &str,
            _time_min: Option<&str>,
            _time_max: Option<&str>,
        ) -> Result<ListEventsResult> {
            let mut list = self.instances_responses.borrow_mut();
            if list.is_empty() {
                Ok(ListEventsResult::default())
            } else {
                Ok(list.remove(0))
            }
        }

        fn insert_event(&self, _calendar_id: &str, event: &GCalEvent) -> Result<GCalEvent> {
            let mut id_num = self.next_id.borrow_mut();
            let id = format!("ev-{}", *id_num);
            *id_num += 1;
            let mut created = event.clone();
            created.id = Some(id);
            created.updated = Some(Utc::now().to_rfc3339());
            self.inserted.borrow_mut().push(created.clone());
            Ok(created)
        }

        fn patch_event(
            &self,
            _calendar_id: &str,
            event_id: &str,
            event: &GCalEvent,
        ) -> Result<GCalEvent> {
            let mut patched = event.clone();
            patched.id = Some(event_id.to_string());
            patched.updated = Some(Utc::now().to_rfc3339());
            self.patched
                .borrow_mut()
                .push((event_id.to_string(), patched.clone()));
            Ok(patched)
        }

        fn delete_event(&self, _calendar_id: &str, event_id: &str) -> Result<()> {
            self.deleted.borrow_mut().push(event_id.to_string());
            Ok(())
        }
    }

    #[test]
    fn push_new_all_day_and_timed_tasks() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();

        let t1 = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "All day".into(),
                position: 0,
            })
            .unwrap();
        db.set_task_due(&t1.id, Some("2026-12-10"), None).unwrap();
        db.set_task_notes(&t1.id, Some("Notes 1")).unwrap();

        let t2 = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Timed".into(),
                position: 1,
            })
            .unwrap();
        db.set_task_due(&t2.id, Some("2026-12-10"), Some("14:30"))
            .unwrap();

        let api = MockCalendarApi::new();
        let mut cfg = GcalConfig::default();
        let stats = sync_once(&db, &api, &mut cfg).unwrap();

        assert_eq!(stats.pushed, 2);
        let inserted = api.inserted.borrow();
        assert_eq!(inserted.len(), 2);
        assert_eq!(
            inserted[0].start.as_ref().unwrap().date.as_deref(),
            Some("2026-12-10")
        );
        assert_eq!(
            inserted[0].end.as_ref().unwrap().date.as_deref(),
            Some("2026-12-11")
        );
        assert_eq!(inserted[0].description.as_deref(), Some("Notes 1"));
        assert!(inserted[1].start.as_ref().unwrap().date_time.is_some());
        assert_eq!(cfg.sync_token.as_deref(), Some("tok-default"));
    }

    #[test]
    fn push_update_and_clear_due_date() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let task = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Initial".into(),
                position: 0,
            })
            .unwrap();
        db.set_task_due(&task.id, Some("2026-12-10"), None).unwrap();

        let api = MockCalendarApi::new();
        let mut cfg = GcalConfig::default();
        sync_once(&db, &api, &mut cfg).unwrap();

        // Update title & notes -> should patch
        std::thread::sleep(std::time::Duration::from_millis(5));
        db.rename_task(&task.id, "Updated").unwrap();
        db.set_task_notes(&task.id, Some("Details")).unwrap();
        let s2 = sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(s2.pushed, 1);
        assert_eq!(api.patched.borrow().len(), 1);
        assert_eq!(
            api.patched.borrow()[0].1.summary.as_deref(),
            Some("Updated")
        );

        // Clear due date -> should delete from GCal and unlink
        db.set_task_due(&task.id, None, None).unwrap();
        let s3 = sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(s3.deleted, 1);
        assert_eq!(api.deleted.borrow().as_slice(), ["ev-1"]);
        assert!(db.find_task_by_gcal_event_id("ev-1").unwrap().is_none());
    }

    #[test]
    fn push_soft_deleted_task_and_purge() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let task = db
            .create_task(&NewTask {
                workspace_id: ws.id.clone(),
                parent_id: None,
                title: "Delete me".into(),
                position: 0,
            })
            .unwrap();
        db.set_task_due(&task.id, Some("2026-12-10"), None).unwrap();

        let api = MockCalendarApi::new();
        let mut cfg = GcalConfig::default();
        sync_once(&db, &api, &mut cfg).unwrap();

        db.soft_delete_task_subtree(&task.id).unwrap();
        let s2 = sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(s2.deleted, 1);
        assert_eq!(api.deleted.borrow().as_slice(), ["ev-1"]);
        assert!(db.list_tasks_pending_gcal_delete().unwrap().is_empty());
    }

    #[test]
    fn pull_new_event_creates_task_in_workspace() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();

        let api = MockCalendarApi::new();
        api.push_list_response(Ok(ListEventsResult {
            items: vec![GCalEvent {
                id: Some("remote-1".into()),
                status: Some("confirmed".into()),
                summary: Some("From Calendar".into()),
                description: Some("Call Alice".into()),
                updated: Some("2026-12-09T12:00:00Z".into()),
                start: Some(GCalDateTime {
                    date: Some("2026-12-15".into()),
                    ..Default::default()
                }),
                end: Some(GCalDateTime {
                    date: Some("2026-12-16".into()),
                    ..Default::default()
                }),
                recurring_event_id: None,
            }],
            next_sync_token: Some("sync-2".into()),
        }));

        let mut cfg = GcalConfig::default();
        let stats = sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(stats.pulled, 1);
        assert_eq!(cfg.sync_token.as_deref(), Some("sync-2"));

        let tasks = db.list_tasks_by_workspace(&ws.id).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "From Calendar");
        assert_eq!(tasks[0].notes.as_deref(), Some("Call Alice"));
        assert_eq!(tasks[0].due_date.as_deref(), Some("2026-12-15"));
    }

    #[test]
    fn pull_cancelled_event_soft_deletes_task() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let task = db
            .create_task_from_gcal(
                &ws.id,
                "Cancelled event",
                None,
                Some("2026-12-15"),
                None,
                60,
                "remote-cancel",
                None,
                "2026-12-09T10:00:00Z",
                "2026-12-09T10:00:00Z",
            )
            .unwrap();

        let api = MockCalendarApi::new();
        api.push_list_response(Ok(ListEventsResult {
            items: vec![GCalEvent {
                id: Some("remote-cancel".into()),
                status: Some("cancelled".into()),
                ..Default::default()
            }],
            next_sync_token: Some("sync-3".into()),
        }));

        let mut cfg = GcalConfig::default();
        let stats = sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(stats.deleted, 1);
        assert!(db.list_tasks_by_workspace(&ws.id).unwrap().is_empty());
        assert!(db.list_tasks_pending_gcal_delete().unwrap().is_empty());
        assert_ne!(task.id, "");
    }

    #[test]
    fn pull_conflict_last_write_wins() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        db.create_task_from_gcal(
            &ws.id,
            "Local Newer",
            None,
            Some("2026-12-15"),
            None,
            60,
            "ev-conflict",
            None,
            "2026-12-09T15:00:00Z",
            "2026-12-09T15:00:00Z",
        )
        .unwrap();

        let api = MockCalendarApi::new();
        // Remote older -> ignored
        api.push_list_response(Ok(ListEventsResult {
            items: vec![GCalEvent {
                id: Some("ev-conflict".into()),
                status: Some("confirmed".into()),
                summary: Some("Remote Older".into()),
                updated: Some("2026-12-09T14:00:00Z".into()),
                start: Some(GCalDateTime {
                    date: Some("2026-12-15".into()),
                    ..Default::default()
                }),
                ..Default::default()
            }],
            next_sync_token: Some("s1".into()),
        }));
        // Remote newer -> wins
        api.push_list_response(Ok(ListEventsResult {
            items: vec![GCalEvent {
                id: Some("ev-conflict".into()),
                status: Some("confirmed".into()),
                summary: Some("Remote Newer".into()),
                updated: Some("2026-12-09T16:00:00Z".into()),
                start: Some(GCalDateTime {
                    date: Some("2026-12-16".into()),
                    ..Default::default()
                }),
                ..Default::default()
            }],
            next_sync_token: Some("s2".into()),
        }));

        let mut cfg = GcalConfig::default();
        let s1 = sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(s1.pulled, 0);
        assert_eq!(
            db.find_task_by_gcal_event_id("ev-conflict")
                .unwrap()
                .unwrap()
                .title,
            "Local Newer"
        );

        let s2 = sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(s2.pulled, 1);
        let updated = db
            .find_task_by_gcal_event_id("ev-conflict")
            .unwrap()
            .unwrap();
        assert_eq!(updated.title, "Remote Newer");
        assert_eq!(updated.due_date.as_deref(), Some("2026-12-16"));
    }

    #[test]
    fn pull_410_gone_resets_sync_token() {
        let db = Database::open_in_memory().unwrap();
        let api = MockCalendarApi::new();
        api.push_list_response(Err(ListEventsError::SyncTokenExpired));
        api.push_list_response(Ok(ListEventsResult {
            items: vec![],
            next_sync_token: Some("fresh-token".into()),
        }));

        let mut cfg = GcalConfig {
            sync_token: Some("stale-token".into()),
            ..Default::default()
        };
        sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(cfg.sync_token.as_deref(), Some("fresh-token"));
    }

    fn make_recurring_event(id: &str, master_id: &str, date: &str) -> GCalEvent {
        GCalEvent {
            id: Some(id.to_string()),
            status: Some("confirmed".to_string()),
            summary: Some("С днем рождения!".to_string()),
            updated: Some("2026-12-09T12:00:00Z".to_string()),
            start: Some(GCalDateTime {
                date: Some(date.to_string()),
                ..Default::default()
            }),
            end: Some(GCalDateTime {
                date: Some(date.to_string()),
                ..Default::default()
            }),
            recurring_event_id: Some(master_id.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn initial_sync_passes_time_max_horizon() {
        let db = Database::open_in_memory().unwrap();
        let api = MockCalendarApi::new();
        let mut cfg = GcalConfig::default();

        sync_once(&db, &api, &mut cfg).unwrap();

        let calls = api.list_calls.borrow();
        assert_eq!(calls.len(), 1);
        let (_, tmin, tmax) = &calls[0];
        let tmin_dt = DateTime::parse_from_rfc3339(tmin.as_deref().unwrap()).unwrap();
        let tmax_dt = DateTime::parse_from_rfc3339(tmax.as_deref().unwrap()).unwrap();
        let days = (tmax_dt - tmin_dt).num_days();
        assert!(
            (364..=366).contains(&days),
            "expected ~365 days, got {days}"
        );
    }

    #[test]
    fn recurring_events_deduplicate_to_earliest_instance() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let api = MockCalendarApi::new();
        api.push_list_response(Ok(ListEventsResult {
            items: vec![
                make_recurring_event("bday_2029", "bday", "2029-09-28"),
                make_recurring_event("bday_2027", "bday", "2027-09-28"),
                make_recurring_event("bday_2028", "bday", "2028-09-28"),
            ],
            next_sync_token: Some("s1".into()),
        }));

        let mut cfg = GcalConfig::default();
        sync_once(&db, &api, &mut cfg).unwrap();

        let tasks = db.list_tasks_by_workspace(&ws.id).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].gcal_event_id.as_deref(), Some("bday_2027"));
        assert_eq!(tasks[0].due_date.as_deref(), Some("2027-09-28"));
        assert_eq!(tasks[0].gcal_recurring_event_id.as_deref(), Some("bday"));
    }

    #[test]
    fn incremental_sync_ignores_later_instance_and_switches_to_earlier() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let api = MockCalendarApi::new();
        api.push_list_response(Ok(ListEventsResult {
            items: vec![make_recurring_event("bday_2028", "bday", "2028-09-28")],
            next_sync_token: Some("s1".into()),
        }));
        api.push_list_response(Ok(ListEventsResult {
            items: vec![make_recurring_event("bday_2030", "bday", "2030-09-28")],
            next_sync_token: Some("s2".into()),
        }));
        api.push_list_response(Ok(ListEventsResult {
            items: vec![make_recurring_event("bday_2027", "bday", "2027-09-28")],
            next_sync_token: Some("s3".into()),
        }));

        let mut cfg = GcalConfig::default();
        sync_once(&db, &api, &mut cfg).unwrap();
        sync_once(&db, &api, &mut cfg).unwrap();
        let tasks = db.list_tasks_by_workspace(&ws.id).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].gcal_event_id.as_deref(), Some("bday_2028"));

        sync_once(&db, &api, &mut cfg).unwrap();
        let tasks = db.list_tasks_by_workspace(&ws.id).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].gcal_event_id.as_deref(), Some("bday_2027"));
        assert_eq!(tasks[0].due_date.as_deref(), Some("2027-09-28"));
    }

    #[test]
    fn completing_recurring_task_pulls_next_instance_without_deleting_remote() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let api = MockCalendarApi::new();
        api.push_list_response(Ok(ListEventsResult {
            items: vec![make_recurring_event("bday_2027", "bday", "2027-09-28")],
            next_sync_token: Some("s1".into()),
        }));
        api.push_instances_response(ListEventsResult {
            items: vec![
                make_recurring_event("bday_2027", "bday", "2027-09-28"),
                make_recurring_event("bday_2028", "bday", "2028-09-28"),
            ],
            next_sync_token: None,
        });

        let mut cfg = GcalConfig::default();
        sync_once(&db, &api, &mut cfg).unwrap();
        let initial = db.list_tasks_by_workspace(&ws.id).unwrap();
        assert_eq!(initial.len(), 1);

        // Complete the 2027 instance locally
        db.set_task_completed(&initial[0].id, true).unwrap();

        let stats = sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(stats.pulled, 1);
        assert!(api.deleted.borrow().is_empty());

        let active = db
            .find_active_task_by_gcal_recurring_id("bday")
            .unwrap()
            .unwrap();
        assert_eq!(active.gcal_event_id.as_deref(), Some("bday_2028"));
        assert_eq!(active.due_date.as_deref(), Some("2028-09-28"));
    }

    #[test]
    fn soft_deleting_recurring_task_does_not_delete_remote_event() {
        let db = Database::open_in_memory().unwrap();
        let ws = db.list_workspaces().unwrap().into_iter().next().unwrap();
        let task = db
            .create_task_from_gcal(
                &ws.id,
                "Birthday",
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
        db.soft_delete_task_subtree(&task.id).unwrap();

        let api = MockCalendarApi::new();
        let mut cfg = GcalConfig::default();
        let stats = sync_once(&db, &api, &mut cfg).unwrap();
        assert_eq!(stats.deleted, 1);
        assert!(api.deleted.borrow().is_empty());
        assert!(db.list_tasks_pending_gcal_delete().unwrap().is_empty());
    }

    #[test]
    fn resolve_target_workspace_ignores_daily_workspaces() {
        let db = Database::open_in_memory().unwrap();
        let workspaces = db.list_workspaces().unwrap();
        let regular = workspaces
            .iter()
            .find(|w| w.kind == WorkspaceKind::Regular)
            .unwrap()
            .clone();
        let daily = workspaces
            .iter()
            .find(|w| w.kind == WorkspaceKind::Daily)
            .unwrap()
            .clone();

        // Even if config points to a Daily workspace, fallback picks a Regular one.
        let cfg = GcalConfig {
            workspace_id: Some(daily.id.clone()),
            ..Default::default()
        };
        let resolved = resolve_target_workspace_id(&db, &cfg).unwrap();
        assert_eq!(resolved, regular.id);
    }
}
