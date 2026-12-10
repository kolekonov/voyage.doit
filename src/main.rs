mod app;
mod date;
mod db;
mod gcal;
mod input;
mod markdown;
mod models;
mod tree;
mod tui;
mod ui;
mod undo;

use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event};

use crate::app::App;
use crate::db::Database;
use crate::gcal::cli::{execute_gcal_command, parse_args, print_main_help, CliCommand};
use crate::gcal::config::GcalConfig;
use crate::gcal::worker::spawn_sync_worker_if_enabled;
use crate::tui::TerminalGuard;

fn main() -> Result<()> {
    match parse_args(std::env::args())? {
        CliCommand::Help => {
            print_main_help();
            return Ok(());
        }
        CliCommand::Gcal(sub) => return execute_gcal_command(sub),
        CliCommand::RunTui => {}
    }

    let db_path = Database::default_db_path()?;
    let db = Database::open(&db_path)?;
    let mut app = App::new(db)?;
    let gcal_cfg_path = GcalConfig::default_path()?;
    app.attach_gcal_config(gcal_cfg_path.clone())?;
    let sync_handle = spawn_sync_worker_if_enabled(db_path, gcal_cfg_path)?;
    if let Some(handle) = &sync_handle {
        app.attach_sync_sender(handle.cmd_tx.clone());
    }
    let mut guard = TerminalGuard::new()?;

    while !app.should_quit {
        if let Some(handle) = &sync_handle {
            while let Some(ev) = handle.try_recv() {
                app.handle_sync_event(ev)?;
            }
        }
        guard.terminal_mut().draw(|frame| ui::render(frame, &app))?;
        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                app.handle_key(key)?;
            }
        }
    }

    Ok(())
}
