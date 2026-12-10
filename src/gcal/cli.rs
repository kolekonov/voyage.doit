use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use chrono::Utc;

use crate::db::Database;
use crate::gcal::auth::{
    embedded_client_credentials, ensure_valid_access_token, parse_credentials_json,
    run_oauth_setup_flow,
};
use crate::gcal::client::HttpCalendarClient;
use crate::gcal::config::GcalConfig;
use crate::gcal::sync::sync_once;
use crate::models::WorkspaceKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    RunTui,
    Gcal(GcalSubcommand),
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GcalSubcommand {
    Setup {
        credentials_path: Option<PathBuf>,
        calendar_id: Option<String>,
        workspace_name: Option<String>,
    },
    Status,
    Sync,
    Resync,
    SetWorkspace {
        name: String,
    },
    Enable,
    Disable,
    Logout,
    Help,
}

pub fn parse_args<I, S>(args: I) -> Result<CliCommand>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let items: Vec<String> = args.into_iter().map(Into::into).collect();
    if items.len() <= 1 {
        return Ok(CliCommand::RunTui);
    }
    match items[1].as_str() {
        "--help" | "-h" | "help" => Ok(CliCommand::Help),
        "gcal" => Ok(CliCommand::Gcal(parse_gcal_args(&items[2..])?)),
        other => bail!("Неизвестная команда: {other}. Используйте --help"),
    }
}

fn parse_gcal_args(args: &[String]) -> Result<GcalSubcommand> {
    if args.is_empty() {
        return Ok(GcalSubcommand::Help);
    }
    match args[0].as_str() {
        "setup" | "login" => parse_setup_args(&args[1..]),
        "status" => Ok(GcalSubcommand::Status),
        "sync" => Ok(GcalSubcommand::Sync),
        "resync" => Ok(GcalSubcommand::Resync),
        "set-workspace" => {
            let name = args
                .get(1)
                .context("set-workspace требует имя workspace")?
                .clone();
            Ok(GcalSubcommand::SetWorkspace { name })
        }
        "enable" => Ok(GcalSubcommand::Enable),
        "disable" => Ok(GcalSubcommand::Disable),
        "logout" => Ok(GcalSubcommand::Logout),
        "--help" | "-h" | "help" => Ok(GcalSubcommand::Help),
        other => bail!("Неизвестная подкоманда gcal: {other}. Используйте gcal --help"),
    }
}

fn parse_setup_args(args: &[String]) -> Result<GcalSubcommand> {
    let mut credentials_path = None;
    let mut calendar_id = None;
    let mut workspace_name = None;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_str() {
            "--credentials" => {
                i += 1;
                let val = args.get(i).context("--credentials требует путь к файлу")?;
                credentials_path = Some(PathBuf::from(val));
            }
            "--calendar" => {
                i += 1;
                let val = args.get(i).context("--calendar требует ID календаря")?;
                calendar_id = Some(val.clone());
            }
            "--workspace" => {
                i += 1;
                let val = args.get(i).context("--workspace требует имя workspace")?;
                workspace_name = Some(val.clone());
            }
            other => bail!("Неизвестный флаг setup: {other}"),
        }
        i += 1;
    }

    Ok(GcalSubcommand::Setup {
        credentials_path,
        calendar_id,
        workspace_name,
    })
}

pub fn print_main_help() {
    println!(
        "voyage-doit — локальный TUI трекер задач с синхронизацией Google Calendar\n\n\
         Использование:\n  \
         voyage-doit                 Запуск TUI\n  \
         voyage-doit gcal <cmd>      Управление синхронизацией Google Calendar\n  \
         voyage-doit --help          Показать справку"
    );
}

pub fn print_gcal_help() {
    println!(
        "Управление Google Calendar:\n  \
         voyage-doit gcal login [--calendar <id>] [--workspace <name>]\n  \
         voyage-doit gcal setup [--credentials <path>] [--calendar <id>] [--workspace <name>]\n  \
         voyage-doit gcal status    Статус синхронизации\n  \
         voyage-doit gcal sync      Одноразовая синхронизация\n  \
         voyage-doit gcal resync    Очистить GCal-задачи и пересинхронизировать\n  \
         voyage-doit gcal set-workspace <name>  Выбрать workspace для событий календаря\n  \
         voyage-doit gcal enable    Включить фоновую синхронизацию\n  \
         voyage-doit gcal disable   Приостановить фоновую синхронизацию\n  \
         voyage-doit gcal logout    Удалить сохранённые токены"
    );
}

pub fn execute_gcal_command(cmd: GcalSubcommand) -> Result<()> {
    let cfg_path = GcalConfig::default_path()?;
    match cmd {
        GcalSubcommand::Help => {
            print_gcal_help();
            Ok(())
        }
        GcalSubcommand::Setup {
            credentials_path,
            calendar_id,
            workspace_name,
        } => cmd_setup(&cfg_path, credentials_path, calendar_id, workspace_name),
        GcalSubcommand::Status => cmd_status(&cfg_path),
        GcalSubcommand::Enable => cmd_set_enabled(&cfg_path, true),
        GcalSubcommand::Disable => cmd_set_enabled(&cfg_path, false),
        GcalSubcommand::Logout => cmd_logout(&cfg_path),
        GcalSubcommand::Sync => cmd_sync(&cfg_path),
        GcalSubcommand::Resync => cmd_resync(&cfg_path),
        GcalSubcommand::SetWorkspace { name } => cmd_set_workspace(&cfg_path, &name),
    }
}

fn cmd_setup(
    cfg_path: &std::path::Path,
    credentials_path: Option<PathBuf>,
    calendar_id: Option<String>,
    workspace_name: Option<String>,
) -> Result<()> {
    let (client_id, client_secret) = if let Some(path) = credentials_path {
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("не удалось прочитать {}", path.display()))?;
        let creds = parse_credentials_json(&raw)?;
        (creds.client_id, creds.client_secret)
    } else if let Some(creds) = embedded_client_credentials() {
        (creds.client_id, creds.client_secret)
    } else {
        let cid = prompt_line("Google OAuth client_id: ")?;
        let csec = prompt_line("Google OAuth client_secret: ")?;
        (cid, csec)
    };

    let tokens = run_oauth_setup_flow(&client_id, &client_secret)?;
    let refresh_token = tokens.refresh_token.context(
        "Google не вернул refresh_token. Попробуйте отозвать доступ приложения и повторить.",
    )?;
    let expires_at = (Utc::now() + chrono::Duration::seconds(tokens.expires_in)).to_rfc3339();

    let db = Database::open(&Database::default_db_path()?)?;
    let target_ws_id = if let Some(name) = workspace_name {
        let ws = db
            .list_workspaces()?
            .into_iter()
            .find(|w| w.kind == WorkspaceKind::Regular && w.name.eq_ignore_ascii_case(&name))
            .with_context(|| format!("обычный workspace '{name}' не найден"))?;
        Some(ws.id)
    } else {
        None
    };

    let mut cfg = GcalConfig::load_optional(cfg_path)?.unwrap_or_default();
    cfg.enabled = true;
    cfg.client_id = client_id;
    cfg.client_secret = client_secret;
    cfg.refresh_token = Some(refresh_token);
    cfg.access_token = Some(tokens.access_token);
    cfg.token_expires_at = Some(expires_at);
    if let Some(cal) = calendar_id {
        cfg.calendar_id = cal;
    }
    if target_ws_id.is_some() {
        cfg.workspace_id = target_ws_id;
    }
    cfg.save(cfg_path)?;

    println!(
        "Google Calendar подключён (календарь: {}). Конфиг: {}",
        cfg.calendar_id,
        cfg_path.display()
    );
    Ok(())
}

fn cmd_status(cfg_path: &std::path::Path) -> Result<()> {
    let Some(cfg) = GcalConfig::load_optional(cfg_path)? else {
        println!("Google Calendar не настроен. Запустите: voyage-doit gcal setup");
        return Ok(());
    };
    println!("Включено: {}", if cfg.enabled { "да" } else { "нет" });
    println!(
        "Авторизация: {}",
        if cfg.is_authorized() {
            "ок"
        } else {
            "нет токена"
        }
    );
    println!("Календарь: {}", cfg.calendar_id);
    let ws_display = match cfg.workspace_id.as_deref() {
        Some(id) => {
            let name = Database::default_db_path()
                .ok()
                .and_then(|p| Database::open(&p).ok())
                .and_then(|db| db.list_workspaces().ok())
                .and_then(|list| list.into_iter().find(|w| w.id == id))
                .map(|w| format!("{} ({id})", w.name));
            name.unwrap_or_else(|| id.to_string())
        }
        None => "первый обычный workspace (по умолчанию)".to_string(),
    };
    println!("Workspace: {ws_display}");
    println!(
        "Последний синк: {}",
        cfg.last_sync_at.as_deref().unwrap_or("никогда")
    );
    Ok(())
}

fn cmd_set_enabled(cfg_path: &std::path::Path, enabled: bool) -> Result<()> {
    let mut cfg = GcalConfig::load_optional(cfg_path)?
        .context("Google Calendar не настроен. Сначала выполните gcal setup")?;
    cfg.enabled = enabled;
    cfg.save(cfg_path)?;
    println!(
        "Синхронизация Google Calendar {}.",
        if enabled {
            "включена"
        } else {
            "приостановлена"
        }
    );
    Ok(())
}

fn cmd_logout(cfg_path: &std::path::Path) -> Result<()> {
    let Some(mut cfg) = GcalConfig::load_optional(cfg_path)? else {
        println!("Конфигурация не найдена.");
        return Ok(());
    };
    cfg.enabled = false;
    cfg.refresh_token = None;
    cfg.access_token = None;
    cfg.token_expires_at = None;
    cfg.sync_token = None;
    cfg.save(cfg_path)?;
    println!("Токены Google Calendar удалены.");
    Ok(())
}

fn cmd_sync(cfg_path: &std::path::Path) -> Result<()> {
    let mut cfg = GcalConfig::load_optional(cfg_path)?
        .context("Google Calendar не настроен. Сначала выполните gcal setup")?;
    let token = ensure_valid_access_token(&mut cfg, cfg_path)?;
    let db = Database::open(&Database::default_db_path()?)?;
    let api = HttpCalendarClient::new(token);
    let stats = sync_once(&db, &api, &mut cfg)?;
    cfg.save(cfg_path)?;
    println!(
        "Синхронизация завершена: отправлено {}, получено {}, удалено {}.",
        stats.pushed, stats.pulled, stats.deleted
    );
    Ok(())
}

fn cmd_resync(cfg_path: &std::path::Path) -> Result<()> {
    let mut cfg = GcalConfig::load_optional(cfg_path)?
        .context("Google Calendar не настроен. Сначала выполните gcal setup")?;
    let token = ensure_valid_access_token(&mut cfg, cfg_path)?;
    let db = Database::open(&Database::default_db_path()?)?;
    let cleared = db.clear_synced_gcal_tasks()?;
    cfg.sync_token = None;
    let api = HttpCalendarClient::new(token);
    let stats = sync_once(&db, &api, &mut cfg)?;
    cfg.save(cfg_path)?;
    println!(
        "Пересинхронизация завершена: очищено {}, получено {}, удалено {}.",
        cleared, stats.pulled, stats.deleted
    );
    Ok(())
}

fn cmd_set_workspace(cfg_path: &std::path::Path, name: &str) -> Result<()> {
    let db = Database::open(&Database::default_db_path()?)?;
    let ws = cmd_set_workspace_with_db(cfg_path, &db, name)?;
    println!("Целевой workspace для Google Calendar: {}", ws);
    Ok(())
}

fn cmd_set_workspace_with_db(
    cfg_path: &std::path::Path,
    db: &Database,
    name: &str,
) -> Result<String> {
    let mut cfg = GcalConfig::load_optional(cfg_path)?
        .context("Google Calendar не настроен. Сначала выполните gcal setup")?;
    let ws = db
        .list_workspaces()?
        .into_iter()
        .find(|w| w.name.eq_ignore_ascii_case(name))
        .with_context(|| format!("workspace '{name}' не найден"))?;
    if ws.kind != WorkspaceKind::Regular {
        bail!(
            "workspace '{}' является Daily-воркспейсом; выберите обычный workspace",
            ws.name
        );
    }
    cfg.workspace_id = Some(ws.id);
    cfg.save(cfg_path)?;
    Ok(ws.name)
}

fn prompt_line(label: &str) -> Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    let trimmed = line.trim().to_string();
    if trimmed.is_empty() {
        bail!("значение не может быть пустым");
    }
    Ok(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cli_subcommands() {
        assert_eq!(parse_args(["voyage-doit"]).unwrap(), CliCommand::RunTui);
        assert_eq!(
            parse_args(["voyage-doit", "--help"]).unwrap(),
            CliCommand::Help
        );
        assert_eq!(
            parse_args(["voyage-doit", "gcal", "status"]).unwrap(),
            CliCommand::Gcal(GcalSubcommand::Status)
        );
        assert_eq!(
            parse_args(["voyage-doit", "gcal", "resync"]).unwrap(),
            CliCommand::Gcal(GcalSubcommand::Resync)
        );
        assert_eq!(
            parse_args(["voyage-doit", "gcal", "set-workspace", "Work"]).unwrap(),
            CliCommand::Gcal(GcalSubcommand::SetWorkspace {
                name: "Work".into()
            })
        );
        assert_eq!(
            parse_args(["voyage-doit", "gcal", "login"]).unwrap(),
            CliCommand::Gcal(GcalSubcommand::Setup {
                credentials_path: None,
                calendar_id: None,
                workspace_name: None,
            })
        );
        assert_eq!(
            parse_args([
                "voyage-doit",
                "gcal",
                "setup",
                "--credentials",
                "/tmp/creds.json",
                "--calendar",
                "work@group.calendar.google.com",
                "--workspace",
                "Work"
            ])
            .unwrap(),
            CliCommand::Gcal(GcalSubcommand::Setup {
                credentials_path: Some(PathBuf::from("/tmp/creds.json")),
                calendar_id: Some("work@group.calendar.google.com".into()),
                workspace_name: Some("Work".into()),
            })
        );
    }

    #[test]
    fn set_workspace_updates_config_and_rejects_daily() {
        let db = Database::open_in_memory().unwrap();
        let work = db.create_workspace("Work", 2).unwrap();
        let tmp = std::env::temp_dir().join(format!(
            "voyage_doit_cli_gcal_{}.json",
            uuid::Uuid::new_v4()
        ));
        GcalConfig::default().save(&tmp).unwrap();

        let err = cmd_set_workspace_with_db(&tmp, &db, "Daily").unwrap_err();
        assert!(err.to_string().contains("Daily"));

        let chosen = cmd_set_workspace_with_db(&tmp, &db, "work").unwrap();
        assert_eq!(chosen, "Work");
        let saved = GcalConfig::load_optional(&tmp).unwrap().unwrap();
        assert_eq!(saved.workspace_id.as_deref(), Some(work.id.as_str()));
        let _ = std::fs::remove_file(&tmp);
    }
}
