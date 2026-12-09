use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::Result;

use crate::db::Database;
use crate::gcal::auth::ensure_valid_access_token;
use crate::gcal::client::HttpCalendarClient;
use crate::gcal::config::GcalConfig;
use crate::gcal::sync::{sync_once, SyncStats};

const POLL_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncCommand {
    SyncNow,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncEvent {
    Started,
    Completed(SyncStats),
    Error(String),
}

pub struct SyncHandle {
    pub cmd_tx: Sender<SyncCommand>,
    pub event_rx: Receiver<SyncEvent>,
    join: Option<JoinHandle<()>>,
}

impl SyncHandle {
    pub fn try_recv(&self) -> Option<SyncEvent> {
        self.event_rx.try_recv().ok()
    }
}

impl Drop for SyncHandle {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(SyncCommand::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

/// Spawns the background sync thread when Google Calendar sync is configured and enabled.
pub fn spawn_sync_worker_if_enabled(
    db_path: PathBuf,
    config_path: PathBuf,
) -> Result<Option<SyncHandle>> {
    let Some(cfg) = GcalConfig::load_optional(&config_path)? else {
        return Ok(None);
    };
    if !cfg.enabled || !cfg.is_authorized() {
        return Ok(None);
    }

    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (event_tx, event_rx) = mpsc::channel();

    let join = thread::spawn(move || {
        run_one_sync(&db_path, &config_path, &event_tx);
        loop {
            match cmd_rx.recv_timeout(POLL_INTERVAL) {
                Ok(SyncCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(SyncCommand::SyncNow) | Err(RecvTimeoutError::Timeout) => {
                    run_one_sync(&db_path, &config_path, &event_tx);
                }
            }
        }
    });

    Ok(Some(SyncHandle {
        cmd_tx,
        event_rx,
        join: Some(join),
    }))
}

fn run_one_sync(db_path: &Path, config_path: &Path, event_tx: &Sender<SyncEvent>) {
    let _ = event_tx.send(SyncEvent::Started);
    match execute_sync_cycle(db_path, config_path) {
        Ok(stats) => {
            let _ = event_tx.send(SyncEvent::Completed(stats));
        }
        Err(err) => {
            let _ = event_tx.send(SyncEvent::Error(err.to_string()));
        }
    }
}

fn execute_sync_cycle(db_path: &Path, config_path: &Path) -> Result<SyncStats> {
    let mut cfg = GcalConfig::load_optional(config_path)?
        .ok_or_else(|| anyhow::anyhow!("gcal config missing"))?;
    if !cfg.enabled {
        return Ok(SyncStats::default());
    }
    let token = ensure_valid_access_token(&mut cfg, config_path)?;
    let db = Database::open(db_path)?;
    let api = HttpCalendarClient::new(token);
    let stats = sync_once(&db, &api, &mut cfg)?;
    cfg.save(config_path)?;
    Ok(stats)
}
