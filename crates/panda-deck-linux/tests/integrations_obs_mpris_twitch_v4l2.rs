use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use panda_deck_core::{CameraControlParam, MediaAction, ObsAction, ObsSceneTarget};
use panda_deck_linux::{
    compute_obs_auth, scan_linux_hardware_topology, CameraController, MockV4l2Backend,
    MprisController, ObsClient, TwitchClient, TwitchCredentials,
};
use serde_json::{json, Value};
use tungstenite::{accept, Message};
use zbus::{OwnedVariant, Variant as ZValue};

#[test]
fn test_obs_ws_v5_auth_scenes_and_mixer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let salt = "testsalt123";
    let challenge = "testchallenge456";
    let password = "supersecret";
    let expected_auth = compute_obs_auth(password, salt, challenge);

    let server_handle = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut ws = accept(stream).unwrap();

        // Send Op 0 Hello
        let hello = json!({
            "op": 0,
            "d": {
                "obsWebSocketVersion": "5.4.0",
                "rpcVersion": 1,
                "authentication": { "challenge": challenge, "salt": salt }
            }
        });
        ws.send(Message::Text(hello.to_string().into())).unwrap();

        // Expect Op 1 Identify
        let Message::Text(id_txt) = ws.read().unwrap() else {
            panic!("expected identify");
        };
        let id_val: Value = serde_json::from_str(&id_txt).unwrap();
        assert_eq!(id_val["op"], 1);
        assert_eq!(id_val["d"]["authentication"], expected_auth);

        ws.send(Message::Text(
            json!({ "op": 2, "d": { "negotiatedRpcVersion": 1 } })
                .to_string()
                .into(),
        ))
        .unwrap();

        let mut current_scene = "Just Chatting".to_string();
        let mut recording = false;
        let mut discord_mul = 0.75f64;

        while let Ok(msg) = ws.read() {
            let Message::Text(txt) = msg else {
                if matches!(msg, Message::Close(_)) {
                    break;
                }
                continue;
            };
            let req: Value = serde_json::from_str(&txt).unwrap();
            let req_type = req["d"]["requestType"].as_str().unwrap_or("");
            let req_id = req["d"]["requestId"].as_str().unwrap_or("");
            let data = &req["d"]["requestData"];

            let resp_data = match req_type {
                "GetSceneList" => json!({
                    "currentProgramSceneName": current_scene,
                    "currentPreviewSceneName": "BRB"
                }),
                "GetStreamStatus" => json!({ "outputActive": false }),
                "GetRecordStatus" => json!({ "outputActive": recording, "outputPaused": false }),
                "GetInputList" => json!({ "inputs": [{ "inputName": "Discord" }] }),
                "GetInputVolume" => json!({ "inputVolumeMul": discord_mul }),
                "GetInputMute" => json!({ "inputMuted": false }),
                "SetCurrentProgramScene" => {
                    current_scene = data["sceneName"].as_str().unwrap().to_string();
                    json!({})
                }
                "ToggleRecord" => {
                    recording = !recording;
                    json!({ "outputActive": recording })
                }
                "SetInputVolume" => {
                    discord_mul = data["inputVolumeMul"].as_f64().unwrap();
                    json!({})
                }
                _ => json!({}),
            };

            let reply = json!({
                "op": 7,
                "d": {
                    "requestType": req_type,
                    "requestId": req_id,
                    "requestStatus": { "result": true, "code": 100 },
                    "responseData": resp_data
                }
            });
            ws.send(Message::Text(reply.to_string().into())).unwrap();
        }
    });

    let client = ObsClient::new("127.0.0.1".to_string(), port, password.to_string());
    let snap = client.refresh_blocking();
    assert!(snap.connected);
    assert_eq!(snap.current_scene, "Just Chatting");

    client
        .execute(
            ObsAction::SwitchScene {
                scene: "GAMING".to_string(),
                target: ObsSceneTarget::Program,
            },
            1,
        )
        .unwrap();
    client.execute(ObsAction::ToggleRecord, 1).unwrap();
    client
        .execute(
            ObsAction::MixerVolume {
                input: "Discord".to_string(),
                step_pct: 5.0,
            },
            2,
        )
        .unwrap();

    let updated = client.state();
    assert_eq!(updated.current_scene, "GAMING");
    assert!(updated.recording);
    let disc = updated.mixer_levels.get("Discord").unwrap();
    assert!((disc.0 - 0.85).abs() < 0.02);

    drop(client);
    let _ = server_handle.join();
}

struct MockMprisPlayer {
    playback_status: String,
    shuffle: bool,
    loop_status: String,
    volume: f64,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl MockMprisPlayer {
    fn play_pause(&mut self) {
        self.playback_status = if self.playback_status == "Playing" {
            "Paused".to_string()
        } else {
            "Playing".to_string()
        };
    }

    fn next(&mut self) {}
    fn previous(&mut self) {}

    #[zbus(property)]
    fn playback_status(&self) -> String {
        self.playback_status.clone()
    }

    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.shuffle
    }

    #[zbus(property)]
    fn set_shuffle(&mut self, val: bool) {
        self.shuffle = val;
    }

    #[zbus(property)]
    fn loop_status(&self) -> String {
        self.loop_status.clone()
    }

    #[zbus(property)]
    fn set_loop_status(&mut self, val: String) {
        self.loop_status = val;
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.volume
    }

    #[zbus(property)]
    fn set_volume(&mut self, val: f64) {
        self.volume = val;
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedVariant> {
        let mut map = HashMap::new();
        map.insert(
            "xesam:title".to_string(),
            ZValue::from("Panda Groove").try_into().unwrap(),
        );
        map.insert(
            "xesam:artist".to_string(),
            ZValue::from(vec!["Panda Synth"]).try_into().unwrap(),
        );
        map
    }
}

#[test]
fn test_live_wsl_dbus_mpris2_controller() {
    let Some(_conn) = zbus::block_on(async {
        let conn = zbus::Connection::session().await.ok()?;
        let player = MockMprisPlayer {
            playback_status: "Paused".to_string(),
            shuffle: false,
            loop_status: "None".to_string(),
            volume: 0.50,
        };
        let bus_name = "org.mpris.MediaPlayer2.pandadecktest";
        conn.object_server()
            .at("/org/mpris/MediaPlayer2", player)
            .await
            .ok()?;
        conn.request_name(bus_name).await.ok()?;
        Some(conn)
    }) else {
        println!("No session D-Bus available; skipping live MPRIS test");
        return;
    };
    let bus_name = "org.mpris.MediaPlayer2.pandadecktest";

    let ctrl = MprisController::new("pandadecktest");
    let players = ctrl.list_players();
    assert!(players.iter().any(|p| p == bus_name));

    let st0 = ctrl.poll_state().expect("poll initial state");
    assert_eq!(st0.title, "Panda Groove");
    assert_eq!(st0.artist, "Panda Synth");
    assert!(!st0.playing);
    assert_eq!(st0.volume_pct, 50);

    let st1 = ctrl.execute(MediaAction::PlayPause, 1).unwrap();
    assert!(st1.playing);

    let st2 = ctrl.execute(MediaAction::ShuffleToggle, 1).unwrap();
    assert!(st2.shuffle);

    let st3 = ctrl.execute(MediaAction::RepeatCycle, 1).unwrap();
    assert_eq!(st3.repeat_mode, "Playlist");

    let st4 = ctrl.execute(MediaAction::VolumeStep(5), 3).unwrap();
    assert_eq!(st4.volume_pct, 65);
}

#[test]
fn test_twitch_helix_mock_http_and_camera_v4l2_and_topology() {
    // 1. Mock HTTP server for Twitch Helix
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let req_clone = Arc::clone(&requests);

    let srv = thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req_str = String::from_utf8_lossy(&buf[..n]).to_string();
            let first_line = req_str.lines().next().unwrap_or("").to_string();
            req_clone.lock().unwrap().push(first_line.clone());

            let body = if first_line.contains("/clips") {
                r#"{"data":[{"id":"clip123","edit_url":"https://clips.twitch.tv/clip123/edit"}]}"#
            } else {
                r#"{"data":[{"viewer_count":42}]}"#
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });

    let tc = TwitchClient::new(TwitchCredentials {
        client_id: "cid".into(),
        oauth_token: "tok".into(),
        broadcaster_id: "123456789".into(),
        api_base_url: format!("http://127.0.0.1:{port}"),
    });
    let clip = tc.create_clip().unwrap();
    assert_eq!(clip.id, "clip123");
    let viewers = tc.fetch_viewer_count().unwrap();
    assert_eq!(viewers, Some(42));
    let _ = srv.join();

    // 2. Facecam Pro V4L2 controller (MockV4l2Backend)
    let cam = CameraController::with_backend(Arc::new(MockV4l2Backend::new()));
    let z = cam.adjust(CameraControlParam::Zoom, 15, 2, true).unwrap();
    assert_eq!(z, 130);
    let wb = cam
        .adjust(CameraControlParam::WhiteBalanceKelvin, 200, -3, true)
        .unwrap();
    assert_eq!(wb, 4600);
    let reset_wb = cam
        .toggle_auto_or_reset(CameraControlParam::WhiteBalanceKelvin)
        .unwrap();
    assert_eq!(reset_wb, 5200);

    // 3. Hardware topology scanner
    let topo = scan_linux_hardware_topology();
    assert!(!topo.udev_rule_hint.is_empty());
    assert!(topo.permissions.iter().any(|p| p.path == "/dev/uinput"));

    let _ = Duration::from_millis(1);
}
