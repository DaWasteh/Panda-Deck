use std::fs;
use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use panda_deck_core::SdkInputEvent;
use panda_deck_hid::DialStripLayout;
use panda_deck_sdk::SdkPluginHost;
use serde_json::{json, Value};
use tempfile::tempdir;
use tungstenite::{client, Message};

#[test]
fn test_sdk_v2_websocket_host_register_dial_and_feedback() {
    let dir = tempdir().unwrap();
    let plugin_dir = dir.path().join("com.example.meter.sdPlugin");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(
        plugin_dir.join("manifest.json"),
        r#"{
  "UUID": "com.example.meter",
  "Name": "Example Meter",
  "Version": "1.2.0",
  "Author": "Panda",
  "CodePath": "plugin.js",
  "Actions": [
    {
      "UUID": "com.example.meter.dial",
      "Name": "Meter Dial",
      "Controllers": ["Encoder"]
    }
  ]
}"#,
    )
    .unwrap();

    let host = SdkPluginHost::start(dir.path()).unwrap();
    let port = host.port();
    assert_eq!(host.snapshot().discovered_plugins.len(), 1);
    assert!(host.snapshot().discovered_plugins[0].linux_supported);

    let stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    let (mut ws, _) = client(format!("ws://127.0.0.1:{port}"), stream).unwrap();

    ws.send(Message::Text(
        json!({
            "event": "registerPlugin",
            "uuid": "com.example.meter"
        })
        .to_string()
        .into(),
    ))
    .unwrap();

    thread::sleep(Duration::from_millis(60));
    assert!(host
        .snapshot()
        .connected_plugin_uuids
        .contains(&"com.example.meter".to_string()));

    let ctx_id = "slot-ctx-1";
    host.send_dial_event(
        "com.example.meter",
        "com.example.meter.dial",
        ctx_id,
        SdkInputEvent::DialRotate(3),
        &json!({"step": 5}),
    );

    let Message::Text(inbound) = ws.read().unwrap() else {
        panic!("expected dialRotate event from host");
    };
    let ev: Value = serde_json::from_str(&inbound).unwrap();
    assert_eq!(ev["event"], "dialRotate");
    assert_eq!(ev["payload"]["ticks"], 3);

    ws.send(Message::Text(
        json!({
            "event": "setFeedbackLayout",
            "context": ctx_id,
            "payload": { "layout": "$B1" }
        })
        .to_string()
        .into(),
    ))
    .unwrap();
    ws.send(Message::Text(
        json!({
            "event": "setFeedback",
            "context": ctx_id,
            "payload": {
                "title": "CPU Load",
                "value": "42%",
                "indicator": { "value": 42 }
            }
        })
        .to_string()
        .into(),
    ))
    .unwrap();

    thread::sleep(Duration::from_millis(60));
    let snap = host.snapshot();
    let ov = snap.slot_overrides.get(ctx_id).expect("slot override present");
    assert_eq!(ov.strip_title.as_deref(), Some("CPU Load"));
    assert_eq!(ov.strip_value.as_deref(), Some("42%"));
    assert_eq!(ov.strip_layout, Some(DialStripLayout::MeterBar));
    assert!((ov.strip_indicator.unwrap() - 0.42).abs() < 0.01);
}
