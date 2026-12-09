use std::fmt;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const GCAL_API_BASE: &str = "https://www.googleapis.com/calendar/v3";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct GCalDateTime {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(rename = "dateTime", skip_serializing_if = "Option::is_none")]
    pub date_time: Option<String>,
    #[serde(rename = "timeZone", skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct GCalEvent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<GCalDateTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<GCalDateTime>,
    #[serde(rename = "recurringEventId", skip_serializing_if = "Option::is_none")]
    pub recurring_event_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListEventsResult {
    pub items: Vec<GCalEvent>,
    pub next_sync_token: Option<String>,
}

#[derive(Debug)]
pub enum ListEventsError {
    SyncTokenExpired,
    Other(anyhow::Error),
}

impl fmt::Display for ListEventsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SyncTokenExpired => write!(f, "Google Calendar syncToken expired (410 Gone)"),
            Self::Other(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ListEventsError {}

impl From<anyhow::Error> for ListEventsError {
    fn from(err: anyhow::Error) -> Self {
        Self::Other(err)
    }
}

/// Abstraction over Google Calendar API v3 for testability without network.
pub trait CalendarApi {
    fn list_events(
        &self,
        calendar_id: &str,
        sync_token: Option<&str>,
        time_min: Option<&str>,
        time_max: Option<&str>,
    ) -> std::result::Result<ListEventsResult, ListEventsError>;

    fn list_instances(
        &self,
        calendar_id: &str,
        recurring_event_id: &str,
        time_min: Option<&str>,
        time_max: Option<&str>,
    ) -> Result<ListEventsResult>;

    fn insert_event(&self, calendar_id: &str, event: &GCalEvent) -> Result<GCalEvent>;

    fn patch_event(
        &self,
        calendar_id: &str,
        event_id: &str,
        event: &GCalEvent,
    ) -> Result<GCalEvent>;

    fn delete_event(&self, calendar_id: &str, event_id: &str) -> Result<()>;
}

#[derive(Debug, Deserialize)]
struct GCalEventListResponse {
    #[serde(default)]
    items: Vec<GCalEvent>,
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
    #[serde(rename = "nextSyncToken")]
    next_sync_token: Option<String>,
}

/// Real Google Calendar REST API v3 client backed by `ureq`.
pub struct HttpCalendarClient {
    access_token: String,
    base_url: String,
}

impl HttpCalendarClient {
    pub fn new(access_token: String) -> Self {
        Self {
            access_token,
            base_url: GCAL_API_BASE.to_string(),
        }
    }

    fn auth_header(&self) -> String {
        format!("Bearer {}", self.access_token)
    }
}

impl CalendarApi for HttpCalendarClient {
    fn list_events(
        &self,
        calendar_id: &str,
        sync_token: Option<&str>,
        time_min: Option<&str>,
        time_max: Option<&str>,
    ) -> std::result::Result<ListEventsResult, ListEventsError> {
        let cal = encode_path_segment(calendar_id);
        let url = format!("{}/calendars/{cal}/events", self.base_url);
        let mut all_items = Vec::new();
        let mut page_token: Option<String> = None;

        loop {
            let mut req = ureq::get(&url)
                .set("Authorization", &self.auth_header())
                .query("singleEvents", "true");

            if let Some(st) = sync_token {
                req = req.query("syncToken", st);
            } else {
                if let Some(tm) = time_min {
                    req = req.query("timeMin", tm);
                }
                if let Some(tmax) = time_max {
                    req = req.query("timeMax", tmax);
                }
            }

            if let Some(pt) = page_token.as_deref() {
                req = req.query("pageToken", pt);
            }

            let resp = match req.call() {
                Ok(r) => r,
                Err(ureq::Error::Status(410, _)) => return Err(ListEventsError::SyncTokenExpired),
                Err(err) => {
                    return Err(ListEventsError::Other(anyhow::anyhow!(
                        "Google Calendar list_events failed: {err}"
                    )))
                }
            };

            let parsed: GCalEventListResponse = resp
                .into_json()
                .context("failed to decode Google Calendar events list")?;
            all_items.extend(parsed.items);

            if let Some(next_page) = parsed.next_page_token {
                page_token = Some(next_page);
            } else {
                return Ok(ListEventsResult {
                    items: all_items,
                    next_sync_token: parsed.next_sync_token,
                });
            }
        }
    }

    fn list_instances(
        &self,
        calendar_id: &str,
        recurring_event_id: &str,
        time_min: Option<&str>,
        time_max: Option<&str>,
    ) -> Result<ListEventsResult> {
        let cal = encode_path_segment(calendar_id);
        let ev = encode_path_segment(recurring_event_id);
        let url = format!("{}/calendars/{cal}/events/{ev}/instances", self.base_url);

        let mut req = ureq::get(&url)
            .set("Authorization", &self.auth_header())
            .query("maxResults", "10");

        if let Some(tm) = time_min {
            req = req.query("timeMin", tm);
        }
        if let Some(tmax) = time_max {
            req = req.query("timeMax", tmax);
        }

        let resp = req
            .call()
            .map_err(|e| anyhow::anyhow!("Google Calendar list_instances failed: {e}"))?;
        let parsed: GCalEventListResponse = resp
            .into_json()
            .context("failed to decode Google Calendar instances list")?;
        Ok(ListEventsResult {
            items: parsed.items,
            next_sync_token: parsed.next_sync_token,
        })
    }

    fn insert_event(&self, calendar_id: &str, event: &GCalEvent) -> Result<GCalEvent> {
        let cal = encode_path_segment(calendar_id);
        let url = format!("{}/calendars/{cal}/events", self.base_url);
        let resp = ureq::post(&url)
            .set("Authorization", &self.auth_header())
            .send_json(event)
            .map_err(|e| anyhow::anyhow!("Google Calendar insert_event failed: {e}"))?;
        let created: GCalEvent = resp
            .into_json()
            .context("failed to decode inserted Google Calendar event")?;
        Ok(created)
    }

    fn patch_event(
        &self,
        calendar_id: &str,
        event_id: &str,
        event: &GCalEvent,
    ) -> Result<GCalEvent> {
        let cal = encode_path_segment(calendar_id);
        let ev = encode_path_segment(event_id);
        let url = format!("{}/calendars/{cal}/events/{ev}", self.base_url);
        let resp = ureq::patch(&url)
            .set("Authorization", &self.auth_header())
            .send_json(event)
            .map_err(|e| anyhow::anyhow!("Google Calendar patch_event failed: {e}"))?;
        let updated: GCalEvent = resp
            .into_json()
            .context("failed to decode patched Google Calendar event")?;
        Ok(updated)
    }

    fn delete_event(&self, calendar_id: &str, event_id: &str) -> Result<()> {
        let cal = encode_path_segment(calendar_id);
        let ev = encode_path_segment(event_id);
        let url = format!("{}/calendars/{cal}/events/{ev}", self.base_url);
        match ureq::delete(&url)
            .set("Authorization", &self.auth_header())
            .call()
        {
            Ok(_) => Ok(()),
            Err(ureq::Error::Status(404 | 410, _)) => Ok(()),
            Err(e) => Err(anyhow::anyhow!("Google Calendar delete_event failed: {e}")),
        }
    }
}

fn encode_path_segment(input: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_recurring_event_id() {
        let json = r#"{
            "id": "master_20270928",
            "status": "confirmed",
            "summary": "Birthday",
            "recurringEventId": "master",
            "start": { "date": "2027-09-28" },
            "end": { "date": "2027-09-29" }
        }"#;
        let ev: GCalEvent = serde_json::from_str(json).unwrap();
        assert_eq!(ev.id.as_deref(), Some("master_20270928"));
        assert_eq!(ev.recurring_event_id.as_deref(), Some("master"));
    }
}
