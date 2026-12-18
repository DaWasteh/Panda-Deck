use panda_deck_hid::protocol::{
    encode_key_image_packets, encode_strip_image_packets, parse_output_packet, ParsedOutputPacket,
    KEY_HEIGHT_PX, KEY_WIDTH_PX, OUTPUT_REPORT_LEN, STRIP_HEIGHT_PX, STRIP_WIDTH_PX,
    STRIP_ZONE_WIDTH_PX,
};
use panda_deck_hid::{
    lookup_elgato_pid, DialStripCardSpec, DialStripLayout, ElgatoModel, HardwareEvent,
    KeyIconKind, KeyVisualSpec, StreamDeckDriver, VirtualStreamDeckPlus,
};

#[test]
fn test_elgato_pid_catalog() {
    let plus = lookup_elgato_pid(0x0084).expect("Stream Deck + spec");
    assert_eq!(plus.model, ElgatoModel::StreamDeckPlus);
    assert_eq!(plus.key_count, 8);
    assert_eq!(plus.dial_count, 4);
    assert_eq!(plus.key_px, 120);
    assert_eq!(plus.strip_size, Some((800, 100)));
    assert_eq!(plus.rotation_deg, 0);

    let cam = lookup_elgato_pid(0x0079).expect("Facecam Pro spec");
    assert_eq!(cam.model, ElgatoModel::FacecamPro);
    assert!(lookup_elgato_pid(0x009A).is_some());
    assert!(lookup_elgato_pid(0x0080).is_some());
}

#[test]
fn test_output_chunk_framing_roundtrip() {
    let dummy_jpeg = vec![0xAB; 2500];
    let key_pkts = encode_key_image_packets(3, &dummy_jpeg).expect("encode key");
    assert_eq!(key_pkts.len(), 3); // 1016 + 1016 + 468
    for (idx, pkt) in key_pkts.iter().enumerate() {
        assert_eq!(pkt.len(), OUTPUT_REPORT_LEN);
        match parse_output_packet(pkt).expect("parse key chunk") {
            ParsedOutputPacket::KeyImageChunk {
                key_index,
                is_last,
                chunk_index,
                data,
            } => {
                assert_eq!(key_index, 3);
                assert_eq!(chunk_index, idx as u16);
                assert_eq!(is_last, idx == 2);
                assert!(!data.is_empty());
            }
            other => panic!("unexpected packet: {other:?}"),
        }
    }

    let strip_pkts = encode_strip_image_packets(200, 0, 200, 100, &dummy_jpeg).expect("encode strip");
    assert_eq!(strip_pkts.len(), 3); // 1008 + 1008 + 484
    match parse_output_packet(&strip_pkts[0]).expect("parse strip chunk") {
        ParsedOutputPacket::StripImageChunk {
            x,
            y,
            width,
            height,
            is_last,
            chunk_index,
            data,
        } => {
            assert_eq!((x, y, width, height), (200, 0, 200, 100));
            assert!(!is_last);
            assert_eq!(chunk_index, 0);
            assert_eq!(data.len(), 1008);
        }
        other => panic!("unexpected strip packet: {other:?}"),
    }
}

#[test]
fn test_virtual_hardware_loopback_keys_strip_features_and_all_events() {
    let (transport, handle) = VirtualStreamDeckPlus::new("PANDA000000001");
    let mut driver = StreamDeckDriver::new(Box::new(transport));

    // Feature reports
    assert_eq!(driver.read_serial_number().unwrap(), "PANDA000000001");
    assert!(driver.read_firmware_version().unwrap().contains("PandaVSD"));
    driver.set_brightness(65).unwrap();
    assert_eq!(handle.snapshot().unwrap().brightness, 65);

    // Render and transmit all 8 keys over 1024-byte HID chunks
    for key in 0..8u8 {
        let spec = KeyVisualSpec {
            title: format!("Scene {}", key + 1),
            badge: if key == 1 { Some("LIVE".to_string()) } else { None },
            bg_top: [30, 42, 68],
            bg_bottom: [14, 18, 28],
            accent: [72, 188, 255],
            icon: KeyIconKind::ObsScene,
            active: key == 1,
            progress: if key == 4 { Some(0.65) } else { None },
            custom_icon: None,
        };
        driver.set_key(key, &spec).unwrap();
    }

    // Render and transmit full 800x100 strip
    let zones = [
        DialStripCardSpec {
            title: "DC MIC".to_string(),
            value_text: "82%".to_string(),
            secondary_text: Some("Input".to_string()),
            accent: [114, 137, 218],
            normalized: Some(0.82),
            muted: false,
            layout: DialStripLayout::MeterBar,
            stack_badge: None,
            icon: KeyIconKind::Mic,
        },
        DialStripCardSpec {
            title: "Discord".to_string(),
            value_text: "-4.2 dB".to_string(),
            secondary_text: Some("OBS Mixer".to_string()),
            accent: [88, 166, 255],
            normalized: Some(0.72),
            muted: false,
            layout: DialStripLayout::MeterBar,
            stack_badge: Some((1, 2)),
            icon: KeyIconKind::Speaker,
        },
        DialStripCardSpec {
            title: "Spotify".to_string(),
            value_text: "64%".to_string(),
            secondary_text: Some("Playing".to_string()),
            accent: [30, 215, 96],
            normalized: Some(0.64),
            muted: false,
            layout: DialStripLayout::MediaCard,
            stack_badge: None,
            icon: KeyIconKind::Spotify,
        },
        DialStripCardSpec {
            title: "MIC".to_string(),
            value_text: "MUTED".to_string(),
            secondary_text: Some("RODE NT-USB".to_string()),
            accent: [235, 87, 87],
            normalized: Some(0.0),
            muted: true,
            layout: DialStripLayout::MeterBar,
            stack_badge: None,
            icon: KeyIconKind::Mic,
        },
    ];
    driver.set_strip_full(&zones, 0, 3).unwrap();

    let snap = handle.snapshot().unwrap();
    assert_eq!(snap.keys.len(), 8);
    assert_eq!(snap.keys[1].dimensions(), (KEY_WIDTH_PX, KEY_HEIGHT_PX));
    assert_eq!(snap.strip.dimensions(), (STRIP_WIDTH_PX, STRIP_HEIGHT_PX));

    // Confirm rendered framebuffers have varied non-blank pixels
    let key1_luma_variance: u32 = snap.keys[1]
        .pixels()
        .map(|p| p[0] as u32 + p[1] as u32 + p[2] as u32)
        .max()
        .unwrap()
        - snap.keys[1]
            .pixels()
            .map(|p| p[0] as u32 + p[1] as u32 + p[2] as u32)
            .min()
            .unwrap();
    assert!(key1_luma_variance > 120, "Key 1 must not be blank");

    // Partial zone 2 update (x=400..600) must leave zone 0 (x=0..200) untouched
    let zone0_before = snap.strip.get_pixel(50, 50).0;
    let updated_zone2 = DialStripCardSpec {
        title: "Spotify".to_string(),
        value_text: "95%".to_string(),
        secondary_text: Some("Boost".to_string()),
        accent: [255, 190, 40],
        normalized: Some(0.95),
        muted: false,
        layout: DialStripLayout::MeterBar,
        stack_badge: None,
        icon: KeyIconKind::Spotify,
    };
    driver.set_strip_zone(2, &updated_zone2, 0, 3).unwrap();
    let snap_after = handle.snapshot().unwrap();
    assert_eq!(snap_after.strip.get_pixel(50, 50).0, zone0_before);
    assert_eq!(snap_after.strip.width(), STRIP_ZONE_WIDTH_PX * 4);

    // Inject all 8 input report types and read them through StreamDeckDriver
    handle.inject_key_press(2, true);
    handle.inject_key_press(2, false);
    handle.inject_dial_press(1, true);
    handle.inject_dial_press(1, false);
    handle.inject_dial_rotate(3, -3);
    handle.inject_dial_rotate(0, 4);
    handle.inject_touch_tap(450, 50, false);
    handle.inject_touch_tap(650, 40, true);
    handle.inject_touch_swipe(700, 50, 120, 50);

    let events = driver.poll_events(0).unwrap();
    assert_eq!(
        events,
        vec![
            HardwareEvent::KeyDown(2),
            HardwareEvent::KeyUp(2),
            HardwareEvent::DialDown(1),
            HardwareEvent::DialUp(1),
            HardwareEvent::DialRotate { dial: 3, ticks: -3 },
            HardwareEvent::DialRotate { dial: 0, ticks: 4 },
            HardwareEvent::TouchTap { x: 450, y: 50, zone: 2 },
            HardwareEvent::TouchLongPress { x: 650, y: 40, zone: 3 },
            HardwareEvent::TouchSwipe { x0: 700, y0: 50, x1: 120, y1: 50 },
        ]
    );

    // Reset feature report clears framebuffers & increments reset_count
    driver.reset_to_logo().unwrap();
    assert_eq!(handle.snapshot().unwrap().reset_count, 1);
}
