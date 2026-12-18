use std::collections::HashMap;

use panda_deck_core::{MediaAction, MediaRuntimeState};
use zbus::{block_on, Connection, OwnedVariant, Proxy, Variant};

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const MPRIS_PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

/// Native Linux D-Bus MPRIS2 controller (`org.mpris.MediaPlayer2.*` — Spotify, VLC, Firefox, etc.).
pub struct MprisController {
    preferred_player: String,
}

impl MprisController {
    pub fn new(preferred_player: impl Into<String>) -> Self {
        Self {
            preferred_player: preferred_player.into(),
        }
    }

    pub fn set_preferred_player(&mut self, player: String) {
        self.preferred_player = player;
    }

    pub fn list_players(&self) -> Vec<String> {
        block_on(async {
            let Ok(conn) = Connection::session().await else {
                return Vec::new();
            };
            list_mpris_bus_names(&conn).await
        })
    }

    pub fn poll_state(&self) -> Option<MediaRuntimeState> {
        let preferred = self.preferred_player.clone();
        block_on(async move {
            let conn = Connection::session().await.ok()?;
            let bus_name = pick_target_bus(&conn, &preferred).await?;
            let proxy = player_proxy(&conn, &bus_name).await.ok()?;

            let status: String = proxy.get_property("PlaybackStatus").await.unwrap_or_default();
            let shuffle: bool = proxy.get_property("Shuffle").await.unwrap_or(false);
            let repeat_mode: String = proxy
                .get_property("LoopStatus")
                .await
                .unwrap_or_else(|_| "None".to_string());
            let volume: f64 = proxy.get_property("Volume").await.unwrap_or(0.8);
            let metadata: HashMap<String, OwnedVariant> =
                proxy.get_property("Metadata").await.unwrap_or_default();

            let title = metadata
                .get("xesam:title")
                .and_then(|v| <&str>::try_from(&**v).ok())
                .unwrap_or("")
                .to_string();

            let artist = metadata
                .get("xesam:artist")
                .and_then(extract_artist_string)
                .unwrap_or_default();

            let player_name = bus_name
                .strip_prefix(MPRIS_PREFIX)
                .unwrap_or(&bus_name)
                .to_string();

            Some(MediaRuntimeState {
                player_name,
                title,
                artist,
                playing: status.eq_ignore_ascii_case("playing"),
                shuffle,
                repeat_mode,
                volume_pct: (volume * 100.0).round().clamp(0.0, 100.0) as u8,
            })
        })
    }

    pub fn execute(&self, action: MediaAction, ticks: i8) -> Result<MediaRuntimeState, String> {
        let preferred = self.preferred_player.clone();
        block_on(async move {
            let conn = Connection::session()
                .await
                .map_err(|e| format!("D-Bus session unavailable: {e}"))?;
            let bus_name = pick_target_bus(&conn, &preferred)
                .await
                .ok_or_else(|| "No MPRIS2 media player running on D-Bus".to_string())?;
            let proxy = player_proxy(&conn, &bus_name).await.map_err(|e| e.to_string())?;

            match action {
                MediaAction::PlayPause => {
                    proxy
                        .call_noreply("PlayPause", &())
                        .await
                        .map_err(|e| e.to_string())?;
                }
                MediaAction::NextTrack => {
                    proxy
                        .call_noreply("Next", &())
                        .await
                        .map_err(|e| e.to_string())?;
                }
                MediaAction::PrevTrack => {
                    proxy
                        .call_noreply("Previous", &())
                        .await
                        .map_err(|e| e.to_string())?;
                }
                MediaAction::ShuffleToggle => {
                    let curr: bool = proxy.get_property("Shuffle").await.unwrap_or(false);
                    proxy
                        .set_property("Shuffle", !curr)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                MediaAction::RepeatCycle => {
                    let curr: String = proxy
                        .get_property("LoopStatus")
                        .await
                        .unwrap_or_else(|_| "None".to_string());
                    let next = match curr.as_str() {
                        "None" => "Playlist",
                        "Playlist" => "Track",
                        _ => "None",
                    };
                    proxy
                        .set_property("LoopStatus", next)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                MediaAction::VolumeStep(step) => {
                    let curr: f64 = proxy.get_property("Volume").await.unwrap_or(0.8);
                    let delta = (step as f64 / 100.0) * (ticks as f64);
                    let next = (curr + delta).clamp(0.0, 1.0);
                    proxy
                        .set_property("Volume", next)
                        .await
                        .map_err(|e| e.to_string())?;
                }
            }

            Ok::<(), String>(())
        })?;

        Ok(self.poll_state().unwrap_or_default())
    }
}

async fn list_mpris_bus_names(conn: &Connection) -> Vec<String> {
    let Ok(dbus) = Proxy::new(
        conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await
    else {
        return Vec::new();
    };
    let names: Vec<String> = dbus.call("ListNames", &()).await.unwrap_or_default();
    names
        .into_iter()
        .filter(|n| n.starts_with(MPRIS_PREFIX))
        .collect()
}

async fn pick_target_bus(conn: &Connection, preferred: &str) -> Option<String> {
    let names = list_mpris_bus_names(conn).await;
    if names.is_empty() {
        return None;
    }
    let needle = preferred.trim().to_ascii_lowercase();
    if !needle.is_empty() {
        if let Some(exact) = names
            .iter()
            .find(|n| n.to_ascii_lowercase().contains(&needle))
        {
            return Some(exact.clone());
        }
    }
    // Prefer whichever player is actively playing
    for name in &names {
        if let Ok(proxy) = player_proxy(conn, name).await {
            if let Ok(st) = proxy.get_property::<String>("PlaybackStatus").await {
                if st.eq_ignore_ascii_case("playing") {
                    return Some(name.clone());
                }
            }
        }
    }
    names.into_iter().next()
}

async fn player_proxy<'a>(conn: &'a Connection, bus_name: &'a str) -> zbus::Result<Proxy<'a>> {
    Proxy::new(conn, bus_name, MPRIS_PATH, MPRIS_PLAYER_IFACE).await
}

fn extract_artist_string(val: &OwnedVariant) -> Option<String> {
    if let Ok(s) = <&str>::try_from(&**val) {
        return Some(s.to_string());
    }
    if let Variant::Array(arr) = &**val {
        let joined: Vec<String> = arr
            .iter()
            .filter_map(|item| <&str>::try_from(item).ok().map(|s| s.to_string()))
            .collect();
        if !joined.is_empty() {
            return Some(joined.join(", "));
        }
    }
    None
}
