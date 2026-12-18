use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::protocol::{
    encode_key_image_packets, encode_strip_image_packets, feature_reset_to_logo,
    feature_set_brightness, parse_ascii_feature, HardwareEvent, InputParserState,
    FEATURE_GET_FIRMWARE_ID, FEATURE_GET_SERIAL_ID, FEATURE_REPORT_LEN, INPUT_REPORT_LEN,
    STREAM_DECK_PLUS_DIALS, STRIP_HEIGHT_PX, STRIP_WIDTH_PX, STRIP_ZONE_WIDTH_PX,
};
use crate::renderer::{DialStripCardSpec, HardwareRenderer, KeyVisualSpec};
use crate::transport::{
    HidPacketDirection, HidPacketLogEntry, HidTransport, HidTransportError, TransportInfo,
};

/// High-level Stream Deck + HID driver uniting transport, framing, input parsing, and JPEG rendering.
pub struct StreamDeckDriver {
    transport: Box<dyn HidTransport>,
    parser: InputParserState,
    renderer: HardwareRenderer,
    packet_log: VecDeque<HidPacketLogEntry>,
    brightness: u8,
}

impl StreamDeckDriver {
    pub fn new(transport: Box<dyn HidTransport>) -> Self {
        Self {
            transport,
            parser: InputParserState::new(),
            renderer: HardwareRenderer::new(),
            packet_log: VecDeque::with_capacity(200),
            brightness: 80,
        }
    }

    pub fn info(&self) -> TransportInfo {
        self.transport.info()
    }

    pub fn is_virtual(&self) -> bool {
        self.transport.is_virtual()
    }

    pub fn renderer(&self) -> &HardwareRenderer {
        &self.renderer
    }

    pub fn brightness(&self) -> u8 {
        self.brightness
    }

    pub fn poll_events(&mut self, timeout_ms: i32) -> Result<Vec<HardwareEvent>, HidTransportError> {
        let mut events = Vec::new();
        let mut buf = [0u8; INPUT_REPORT_LEN];
        for _ in 0..32 {
            let n = self.transport.read_input(&mut buf, timeout_ms)?;
            if n == 0 {
                break;
            }
            let parsed = self.parser.parse_input_report(&buf[..n])?;
            for ev in &parsed {
                self.push_log(
                    HidPacketDirection::In,
                    "HID IN",
                    format!("{ev:?}"),
                    &buf[..n.min(16)],
                );
            }
            events.extend(parsed);
            if timeout_ms > 0 {
                // Subsequent drain iterations should be non-blocking
                break;
            }
        }
        Ok(events)
    }

    pub fn set_key(&mut self, key_index: u8, spec: &KeyVisualSpec) -> Result<(), HidTransportError> {
        let jpeg = self.renderer.render_key_jpeg(spec, 88)?;
        let packets = encode_key_image_packets(key_index, &jpeg)?;
        for pkt in &packets {
            self.transport.write_output(pkt)?;
        }
        if let Some(first) = packets.first() {
            self.push_log(
                HidPacketDirection::Out,
                "0x02 0x07 KEY",
                format!("Key {key_index} '{}' ({} B, {} pkts)", spec.title, jpeg.len(), packets.len()),
                &first[..16],
            );
        }
        Ok(())
    }

    pub fn set_strip_full(
        &mut self,
        zones: &[DialStripCardSpec; STREAM_DECK_PLUS_DIALS],
        page_idx: usize,
        page_count: usize,
    ) -> Result<(), HidTransportError> {
        let jpeg = self.renderer.render_strip_full_jpeg(zones, page_idx, page_count, 88)?;
        let packets = encode_strip_image_packets(0, 0, STRIP_WIDTH_PX as u16, STRIP_HEIGHT_PX as u16, &jpeg)?;
        for pkt in &packets {
            self.transport.write_output(pkt)?;
        }
        if let Some(first) = packets.first() {
            self.push_log(
                HidPacketDirection::Out,
                "0x02 0x0C STRIP",
                format!("Full Strip 800x100 ({} B, {} pkts)", jpeg.len(), packets.len()),
                &first[..16],
            );
        }
        Ok(())
    }

    pub fn set_strip_zone(
        &mut self,
        zone_idx: usize,
        spec: &DialStripCardSpec,
        page_idx: usize,
        page_count: usize,
    ) -> Result<(), HidTransportError> {
        let (x, jpeg) = self
            .renderer
            .render_strip_zone_jpeg(spec, zone_idx, Some((page_idx, page_count)), 88)?;
        let packets =
            encode_strip_image_packets(x, 0, STRIP_ZONE_WIDTH_PX as u16, STRIP_HEIGHT_PX as u16, &jpeg)?;
        for pkt in &packets {
            self.transport.write_output(pkt)?;
        }
        if let Some(first) = packets.first() {
            self.push_log(
                HidPacketDirection::Out,
                "0x02 0x0C ZONE",
                format!("Zone {zone_idx} '{}' ({} B, {} pkts)", spec.title, jpeg.len(), packets.len()),
                &first[..16],
            );
        }
        Ok(())
    }

    pub fn set_brightness(&mut self, percent: u8) -> Result<(), HidTransportError> {
        let clamped = percent.min(100);
        let report = feature_set_brightness(clamped);
        self.transport.send_feature(&report)?;
        self.brightness = clamped;
        self.push_log(
            HidPacketDirection::Feature,
            "0x03 0x08 BRIGHT",
            format!("Brightness {clamped}%"),
            &report[..4],
        );
        Ok(())
    }

    pub fn reset_to_logo(&mut self) -> Result<(), HidTransportError> {
        let report = feature_reset_to_logo();
        self.transport.send_feature(&report)?;
        self.push_log(
            HidPacketDirection::Feature,
            "0x03 0x02 RESET",
            "Reset to Logo".to_string(),
            &report[..4],
        );
        Ok(())
    }

    pub fn read_firmware_version(&mut self) -> Result<String, HidTransportError> {
        let mut buf = [0u8; FEATURE_REPORT_LEN];
        buf[0] = FEATURE_GET_FIRMWARE_ID;
        let n = self.transport.get_feature(&mut buf)?;
        Ok(parse_ascii_feature(&buf[..n], 6))
    }

    pub fn read_serial_number(&mut self) -> Result<String, HidTransportError> {
        let mut buf = [0u8; FEATURE_REPORT_LEN];
        buf[0] = FEATURE_GET_SERIAL_ID;
        let n = self.transport.get_feature(&mut buf)?;
        Ok(parse_ascii_feature(&buf[..n], 2))
    }

    pub fn recent_packets(&self) -> Vec<HidPacketLogEntry> {
        self.packet_log.iter().cloned().collect()
    }

    fn push_log(&mut self, direction: HidPacketDirection, cmd: &str, summary: String, bytes: &[u8]) {
        if self.packet_log.len() >= 180 {
            self.packet_log.pop_front();
        }
        let hex = bytes
            .iter()
            .take(16)
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        self.packet_log.push_back(HidPacketLogEntry {
            timestamp_ms: ts,
            direction,
            command_label: cmd.to_string(),
            summary,
            bytes_hex_preview: hex,
        });
    }
}
