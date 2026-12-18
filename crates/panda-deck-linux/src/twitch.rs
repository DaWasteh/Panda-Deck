use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TwitchCredentials {
    pub client_id: String,
    pub oauth_token: String,
    pub broadcaster_id: String,
    pub api_base_url: String,
}

impl Default for TwitchCredentials {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            oauth_token: String::new(),
            broadcaster_id: String::new(),
            api_base_url: "https://api.twitch.tv/helix".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TwitchClipResponse {
    pub id: String,
    pub edit_url: String,
}

/// Pure-Rust Twitch Helix API client (`ureq` + `rustls`, zero `openssl-sys`).
pub struct TwitchClient {
    creds: TwitchCredentials,
}

impl TwitchClient {
    pub fn new(creds: TwitchCredentials) -> Self {
        Self { creds }
    }

    pub fn set_credentials(&mut self, creds: TwitchCredentials) {
        self.creds = creds;
    }

    pub fn create_clip(&self) -> Result<TwitchClipResponse, String> {
        self.ensure_configured()?;
        let url = format!(
            "{}/clips?broadcaster_id={}",
            self.creds.api_base_url.trim_end_matches('/'),
            self.creds.broadcaster_id
        );
        let mut resp = ureq::post(&url)
            .header("Client-Id", &self.creds.client_id)
            .header("Authorization", &format!("Bearer {}", self.creds.oauth_token))
            .send_empty()
            .map_err(|e| format!("Twitch Create Clip failed: {e}"))?;

        let body: serde_json::Value = resp.body_mut().read_json().map_err(|e| e.to_string())?;
        let first = body
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|arr| arr.first())
            .ok_or_else(|| "Twitch API returned empty clip data".to_string())?;

        Ok(TwitchClipResponse {
            id: first.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            edit_url: first
                .get("edit_url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        })
    }

    pub fn create_marker(&self, description: &str) -> Result<String, String> {
        self.ensure_configured()?;
        let url = format!(
            "{}/streams/markers",
            self.creds.api_base_url.trim_end_matches('/')
        );
        let payload = json!({
            "user_id": self.creds.broadcaster_id,
            "description": description
        });
        ureq::post(&url)
            .header("Client-Id", &self.creds.client_id)
            .header("Authorization", &format!("Bearer {}", self.creds.oauth_token))
            .send_json(payload)
            .map_err(|e| format!("Twitch Marker failed: {e}"))?;
        Ok("Twitch stream marker added".to_string())
    }

    pub fn send_announcement(&self, message: &str) -> Result<String, String> {
        self.ensure_configured()?;
        let url = format!(
            "{}/chat/announcements?broadcaster_id={}&moderator_id={}",
            self.creds.api_base_url.trim_end_matches('/'),
            self.creds.broadcaster_id,
            self.creds.broadcaster_id
        );
        ureq::post(&url)
            .header("Client-Id", &self.creds.client_id)
            .header("Authorization", &format!("Bearer {}", self.creds.oauth_token))
            .send_json(json!({ "message": message, "color": "primary" }))
            .map_err(|e| format!("Twitch Announcement failed: {e}"))?;
        Ok("Twitch announcement sent".to_string())
    }

    pub fn fetch_viewer_count(&self) -> Result<Option<u32>, String> {
        self.ensure_configured()?;
        let url = format!(
            "{}/streams?user_id={}",
            self.creds.api_base_url.trim_end_matches('/'),
            self.creds.broadcaster_id
        );
        let mut resp = ureq::get(&url)
            .header("Client-Id", &self.creds.client_id)
            .header("Authorization", &format!("Bearer {}", self.creds.oauth_token))
            .call()
            .map_err(|e| format!("Twitch Streams failed: {e}"))?;
        let body: serde_json::Value = resp.body_mut().read_json().map_err(|e| e.to_string())?;
        let viewers = body
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|arr| arr.first())
            .and_then(|s| s.get("viewer_count"))
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);
        Ok(viewers)
    }

    fn ensure_configured(&self) -> Result<(), String> {
        if self.creds.client_id.trim().is_empty()
            || self.creds.oauth_token.trim().is_empty()
            || self.creds.broadcaster_id.trim().is_empty()
        {
            return Err("Twitch Client ID, OAuth token, or Broadcaster ID not configured".to_string());
        }
        Ok(())
    }
}
