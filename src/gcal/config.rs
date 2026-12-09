use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::db::Database;

/// Persisted Google Calendar synchronization settings and OAuth2 tokens.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GcalConfig {
    pub enabled: bool,
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: Option<String>,
    pub access_token: Option<String>,
    pub token_expires_at: Option<String>,
    pub calendar_id: String,
    pub workspace_id: Option<String>,
    pub sync_token: Option<String>,
    pub last_sync_at: Option<String>,
}

impl Default for GcalConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: None,
            access_token: None,
            token_expires_at: None,
            calendar_id: "primary".to_string(),
            workspace_id: None,
            sync_token: None,
            last_sync_at: None,
        }
    }
}

impl GcalConfig {
    pub fn default_path() -> Result<PathBuf> {
        let db_path = Database::default_db_path()?;
        let dir = db_path
            .parent()
            .context("database path has no parent directory")?;
        Ok(dir.join("gcal.json"))
    }

    pub fn load_optional(path: &Path) -> Result<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read gcal config {}", path.display()))?;
        let cfg: Self = serde_json::from_str(&raw)
            .with_context(|| format!("failed to parse gcal config {}", path.display()))?;
        Ok(Some(cfg))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create config directory {}", parent.display())
            })?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)
            .with_context(|| format!("failed to write gcal config {}", path.display()))?;
        restrict_permissions(path)?;
        Ok(())
    }

    pub fn is_authorized(&self) -> bool {
        !self.client_id.is_empty() && !self.client_secret.is_empty() && self.refresh_token.is_some()
    }
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .with_context(|| format!("failed to chmod 0600 {}", path.display()))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("voyage_doit_test_{}", uuid::Uuid::new_v4()));
        let path = dir.join("gcal.json");

        assert!(GcalConfig::load_optional(&path).unwrap().is_none());

        let cfg = GcalConfig {
            enabled: true,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: Some("rtok".into()),
            access_token: Some("atok".into()),
            token_expires_at: Some("2026-12-09T12:00:00Z".into()),
            calendar_id: "primary".into(),
            workspace_id: Some("ws-1".into()),
            sync_token: Some("sync-1".into()),
            last_sync_at: None,
        };
        cfg.save(&path).unwrap();

        let loaded = GcalConfig::load_optional(&path).unwrap().unwrap();
        assert_eq!(loaded, cfg);
        assert!(loaded.is_authorized());

        let _ = fs::remove_dir_all(&dir);
    }
}
