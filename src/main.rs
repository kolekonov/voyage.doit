mod app;
mod date;
mod db;
mod input;
mod markdown;
mod models;
mod tree;
mod tui;
mod ui;
mod undo;

use anyhow::Result;
use crossterm::event::{self, Event};

use crate::app::App;
use crate::db::Database;
use crate::tui::TerminalGuard;

fn main() -> Result<()> {
    let db_path = Database::default_db_path()?;
    let db = Database::open(&db_path)?;
    let mut app = App::new(db)?;
    let mut guard = TerminalGuard::new()?;

    while !app.should_quit {
        guard.terminal_mut().draw(|frame| ui::render(frame, &app))?;
        if let Event::Key(key) = event::read()? {
            app.handle_key(key)?;
        }
    }

    Ok(())
}
