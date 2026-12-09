use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;

use crate::gcal::config::GcalConfig;

const OAUTH_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const OAUTH_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const CALENDAR_SCOPE: &str = "https://www.googleapis.com/auth/calendar";

/// Built-in Desktop OAuth2 client credentials (can be hardcoded here or set via env at compile time).
pub const DEFAULT_CLIENT_ID: &str = match option_env!("VOYAGE_GCAL_CLIENT_ID") {
    Some(v) => v,
    None => "",
};
pub const DEFAULT_CLIENT_SECRET: &str = match option_env!("VOYAGE_GCAL_CLIENT_SECRET") {
    Some(v) => v,
    None => "",
};

/// Returns embedded Desktop OAuth2 credentials when configured.
pub fn embedded_client_credentials() -> Option<ClientCredentials> {
    let id = DEFAULT_CLIENT_ID.trim();
    let secret = DEFAULT_CLIENT_SECRET.trim();
    if id.is_empty() || secret.is_empty() {
        None
    } else {
        Some(ClientCredentials {
            client_id: id.to_string(),
            client_secret: secret.to_string(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientCredentials {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Debug, Deserialize)]
struct CredentialsFile {
    installed: Option<RawClientCredentials>,
    web: Option<RawClientCredentials>,
}

#[derive(Debug, Deserialize)]
struct RawClientCredentials {
    client_id: String,
    client_secret: String,
}

#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub expires_in: i64,
    pub refresh_token: Option<String>,
}

/// Parses Google Cloud Desktop/Web OAuth `credentials.json`.
pub fn parse_credentials_json(raw: &str) -> Result<ClientCredentials> {
    let parsed: CredentialsFile =
        serde_json::from_str(raw).context("invalid Google credentials.json format")?;
    let creds = parsed
        .installed
        .or(parsed.web)
        .context("credentials.json must contain 'installed' or 'web' section")?;
    if creds.client_id.trim().is_empty() || creds.client_secret.trim().is_empty() {
        bail!("client_id and client_secret in credentials.json must not be empty");
    }
    Ok(ClientCredentials {
        client_id: creds.client_id,
        client_secret: creds.client_secret,
    })
}

pub fn build_auth_url(client_id: &str, redirect_uri: &str) -> String {
    format!(
        "{OAUTH_AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent",
        url_encode(client_id),
        url_encode(redirect_uri),
        url_encode(CALENDAR_SCOPE),
    )
}

/// Extracts `code` query parameter from the first HTTP request line (e.g. `GET /?code=abc&scope=... HTTP/1.1`).
pub fn extract_code_from_http_request(request_line: &str) -> Result<String> {
    let target = request_line
        .split_whitespace()
        .nth(1)
        .context("malformed HTTP request line")?;
    let query = target
        .split_once('?')
        .map(|(_, q)| q)
        .context("OAuth callback missing query parameters")?;

    for pair in query.split('&') {
        if let Some((key, val)) = pair.split_once('=') {
            if key == "error" {
                bail!("Google OAuth error: {}", percent_decode(val));
            }
            if key == "code" && !val.is_empty() {
                return Ok(percent_decode(val));
            }
        }
    }
    bail!("OAuth callback did not contain 'code'")
}

/// Runs an interactive local-loopback OAuth2 flow in the user's browser.
pub fn run_oauth_setup_flow(client_id: &str, client_secret: &str) -> Result<TokenResponse> {
    let listener =
        TcpListener::bind("127.0.0.1:0").context("failed to bind local OAuth callback listener")?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}");
    let auth_url = build_auth_url(client_id, &redirect_uri);

    println!("Откройте ссылку в браузере для авторизации Google Calendar:");
    println!("{auth_url}");
    let _ = try_open_browser(&auth_url);

    let (mut stream, _) = listener
        .accept()
        .context("failed to accept OAuth callback connection")?;
    let mut reader = BufReader::new(&stream);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;

    let code_res = extract_code_from_http_request(&request_line);
    let body = if code_res.is_ok() {
        "<html><body><h3>voyage.doit: авторизация завершена.</h3><p>Можно закрыть эту вкладку.</p></body></html>"
    } else {
        "<html><body><h3>Ошибка авторизации</h3><p>Проверьте вывод терминала.</p></body></html>"
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();

    let code = code_res?;
    exchange_code_for_tokens(client_id, client_secret, &code, &redirect_uri)
}

pub fn exchange_code_for_tokens(
    client_id: &str,
    client_secret: &str,
    code: &str,
    redirect_uri: &str,
) -> Result<TokenResponse> {
    let resp = ureq::post(OAUTH_TOKEN_URL)
        .send_form(&[
            ("code", code),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("redirect_uri", redirect_uri),
            ("grant_type", "authorization_code"),
        ])
        .map_err(|e| anyhow::anyhow!("OAuth token exchange failed: {e}"))?;
    resp.into_json()
        .context("failed to parse OAuth token response")
}

pub fn refresh_access_token(
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Result<TokenResponse> {
    let resp = ureq::post(OAUTH_TOKEN_URL)
        .send_form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .map_err(|e| anyhow::anyhow!("OAuth token refresh failed: {e}"))?;
    resp.into_json()
        .context("failed to parse OAuth refresh response")
}

/// Returns a valid access token, refreshing and persisting `gcal.json` if expired.
pub fn ensure_valid_access_token(config: &mut GcalConfig, config_path: &Path) -> Result<String> {
    let now = Utc::now();
    if let (Some(tok), Some(exp)) = (&config.access_token, &config.token_expires_at) {
        if let Ok(exp_dt) = DateTime::parse_from_rfc3339(exp) {
            if exp_dt.with_timezone(&Utc) > now + Duration::seconds(60) {
                return Ok(tok.clone());
            }
        }
    }

    let refresh_token = config
        .refresh_token
        .as_deref()
        .context("Google Calendar is not authorized (missing refresh_token)")?;
    let refreshed = refresh_access_token(&config.client_id, &config.client_secret, refresh_token)?;
    let expires_at = (now + Duration::seconds(refreshed.expires_in)).to_rfc3339();
    config.access_token = Some(refreshed.access_token.clone());
    config.token_expires_at = Some(expires_at);
    if let Some(new_rt) = refreshed.refresh_token {
        config.refresh_token = Some(new_rt);
    }
    config.save(config_path)?;
    Ok(refreshed.access_token)
}

fn try_open_browser(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(not(target_os = "macos"))]
    let mut cmd = Command::new("xdg-open");

    cmd.arg(url).spawn().map(|_| ())
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_installed_credentials_json() {
        let raw = r#"{
            "installed": {
                "client_id": "123.apps.googleusercontent.com",
                "client_secret": "secret-xyz"
            }
        }"#;
        let creds = parse_credentials_json(raw).unwrap();
        assert_eq!(creds.client_id, "123.apps.googleusercontent.com");
        assert_eq!(creds.client_secret, "secret-xyz");
    }

    #[test]
    fn extract_auth_code_from_http_request() {
        let req =
            "GET /?code=4%2F0AfJohX&scope=https://www.googleapis.com/auth/calendar HTTP/1.1\r\n";
        let code = extract_code_from_http_request(req).unwrap();
        assert_eq!(code, "4/0AfJohX");
    }
}
