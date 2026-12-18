use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Stream Deck + USB HID frame sizes and physical dimensions.
pub const INPUT_REPORT_LEN: usize = 512;
pub const OUTPUT_REPORT_LEN: usize = 1024;
pub const FEATURE_REPORT_LEN: usize = 32;

pub const KEY_IMAGE_HEADER_LEN: usize = 8;
pub const MAX_KEY_CHUNK_BYTES: usize = OUTPUT_REPORT_LEN - KEY_IMAGE_HEADER_LEN; // 1016

pub const STRIP_IMAGE_HEADER_LEN: usize = 16;
pub const MAX_STRIP_CHUNK_BYTES: usize = OUTPUT_REPORT_LEN - STRIP_IMAGE_HEADER_LEN; // 1008

pub const STREAM_DECK_PLUS_KEYS: usize = 8;
pub const STREAM_DECK_PLUS_DIALS: usize = 4;
pub const KEY_WIDTH_PX: u32 = 120;
pub const KEY_HEIGHT_PX: u32 = 120;
pub const STRIP_WIDTH_PX: u32 = 800;
pub const STRIP_HEIGHT_PX: u32 = 100;
pub const STRIP_ZONE_WIDTH_PX: u32 = 200;

/// HID Report IDs & Command opcodes for Stream Deck + (PID `0x0084`).
pub const INPUT_REPORT_ID: u8 = 0x01;
pub const INPUT_CMD_KEYS: u8 = 0x00;
pub const INPUT_CMD_TOUCH: u8 = 0x02;
pub const INPUT_CMD_DIAL: u8 = 0x03;

pub const TOUCH_TYPE_TAP: u8 = 0x01;
pub const TOUCH_TYPE_LONG_PRESS: u8 = 0x02;
pub const TOUCH_TYPE_SWIPE: u8 = 0x03;

pub const DIAL_TYPE_PRESS: u8 = 0x00;
pub const DIAL_TYPE_ROTATE: u8 = 0x01;

pub const OUTPUT_REPORT_ID: u8 = 0x02;
pub const OUTPUT_CMD_KEY_IMAGE: u8 = 0x07;
pub const OUTPUT_CMD_STRIP_IMAGE: u8 = 0x0C;

pub const FEATURE_CMD_REPORT_ID: u8 = 0x03;
pub const FEATURE_SUB_RESET: u8 = 0x02;
pub const FEATURE_SUB_BRIGHTNESS: u8 = 0x08;
pub const FEATURE_GET_FIRMWARE_ID: u8 = 0x05;
pub const FEATURE_GET_SERIAL_ID: u8 = 0x06;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("input report too short ({0} bytes)")]
    InputTooShort(usize),
    #[error("unexpected input report id: 0x{0:02x}")]
    InvalidInputReportId(u8),
    #[error("unexpected output report id: 0x{0:02x}")]
    InvalidOutputReportId(u8),
    #[error("output packet too short ({0} bytes)")]
    OutputTooShort(usize),
    #[error("invalid key index {0} (expected 0..8)")]
    InvalidKeyIndex(u8),
    #[error("invalid touch strip window rectangle ({x},{y} {width}x{height})")]
    InvalidStripRect {
        x: u16,
        y: u16,
        width: u16,
        height: u16,
    },
    #[error("image payload cannot be empty")]
    EmptyImagePayload,
    #[error("image encoding error: {0}")]
    ImageEncode(String),
}

/// High-level hardware interaction events decoded from Stream Deck + input reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HardwareEvent {
    KeyDown(u8),
    KeyUp(u8),
    DialDown(u8),
    DialUp(u8),
    DialRotate { dial: u8, ticks: i8 },
    TouchTap { x: u16, y: u16, zone: u8 },
    TouchLongPress { x: u16, y: u16, zone: u8 },
    TouchSwipe { x0: u16, y0: u16, x1: u16, y1: u16 },
}

/// Stateful edge-detector for raw HID input reports (`Report ID 0x01`).
#[derive(Debug, Clone)]
pub struct InputParserState {
    prev_keys: [bool; 32],
    prev_dials: [bool; 8],
}

impl Default for InputParserState {
    fn default() -> Self {
        Self::new()
    }
}

impl InputParserState {
    pub fn new() -> Self {
        Self {
            prev_keys: [false; 32],
            prev_dials: [false; 8],
        }
    }

    pub fn key_state(&self, key: usize) -> bool {
        self.prev_keys.get(key).copied().unwrap_or(false)
    }

    pub fn dial_state(&self, dial: usize) -> bool {
        self.prev_dials.get(dial).copied().unwrap_or(false)
    }

    /// Parses one raw Stream Deck + HID input report into edge-triggered `HardwareEvent`s.
    pub fn parse_input_report(&mut self, buf: &[u8]) -> Result<Vec<HardwareEvent>, ProtocolError> {
        if buf.len() < 4 {
            return Err(ProtocolError::InputTooShort(buf.len()));
        }
        if buf[0] != INPUT_REPORT_ID {
            return Err(ProtocolError::InvalidInputReportId(buf[0]));
        }

        let cmd = buf[1];
        let payload_len = u16::from_le_bytes([buf[2], buf[3]]) as usize;
        let payload_end = (4 + payload_len).min(buf.len());
        let payload = &buf[4..payload_end];
        let mut events = Vec::new();

        match cmd {
            INPUT_CMD_KEYS => {
                let count = payload.len().min(self.prev_keys.len());
                for (idx, &state_byte) in payload.iter().take(count).enumerate() {
                    let pressed = state_byte != 0;
                    if pressed != self.prev_keys[idx] {
                        self.prev_keys[idx] = pressed;
                        events.push(if pressed {
                            HardwareEvent::KeyDown(idx as u8)
                        } else {
                            HardwareEvent::KeyUp(idx as u8)
                        });
                    }
                }
            }
            INPUT_CMD_TOUCH => {
                if payload.len() >= 6 {
                    let gesture = payload[0];
                    // payload[1] = finger count / flags
                    let x0 = u16::from_le_bytes([payload[2], payload[3]]);
                    let y0 = u16::from_le_bytes([payload[4], payload[5]]);
                    let zone = touch_x_to_zone(x0);
                    match gesture {
                        TOUCH_TYPE_TAP => {
                            events.push(HardwareEvent::TouchTap { x: x0, y: y0, zone });
                        }
                        TOUCH_TYPE_LONG_PRESS => {
                            events.push(HardwareEvent::TouchLongPress { x: x0, y: y0, zone });
                        }
                        TOUCH_TYPE_SWIPE if payload.len() >= 10 => {
                            let x1 = u16::from_le_bytes([payload[6], payload[7]]);
                            let y1 = u16::from_le_bytes([payload[8], payload[9]]);
                            events.push(HardwareEvent::TouchSwipe { x0, y0, x1, y1 });
                        }
                        _ => {}
                    }
                }
            }
            INPUT_CMD_DIAL if !payload.is_empty() => {
                let sub_type = payload[0];
                let dial_bytes = &payload[1..];
                let count = dial_bytes.len().min(self.prev_dials.len());
                match sub_type {
                    DIAL_TYPE_PRESS => {
                        for (idx, &b) in dial_bytes.iter().take(count).enumerate() {
                            let pressed = b != 0;
                            if pressed != self.prev_dials[idx] {
                                self.prev_dials[idx] = pressed;
                                events.push(if pressed {
                                    HardwareEvent::DialDown(idx as u8)
                                } else {
                                    HardwareEvent::DialUp(idx as u8)
                                });
                            }
                        }
                    }
                    DIAL_TYPE_ROTATE => {
                        for (idx, &b) in dial_bytes.iter().take(count).enumerate() {
                            let ticks = b as i8;
                            if ticks != 0 {
                                events.push(HardwareEvent::DialRotate {
                                    dial: idx as u8,
                                    ticks,
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }

        Ok(events)
    }
}

pub fn touch_x_to_zone(x: u16) -> u8 {
    ((x as usize) / (STRIP_ZONE_WIDTH_PX as usize)).min(STREAM_DECK_PLUS_DIALS - 1) as u8
}

/// Builds a 512-byte HID key-state input report (`0x01 0x00`).
pub fn encode_keys_input_report(states: &[bool; STREAM_DECK_PLUS_KEYS]) -> [u8; INPUT_REPORT_LEN] {
    let mut buf = [0u8; INPUT_REPORT_LEN];
    buf[0] = INPUT_REPORT_ID;
    buf[1] = INPUT_CMD_KEYS;
    buf[2..4].copy_from_slice(&(STREAM_DECK_PLUS_KEYS as u16).to_le_bytes());
    for (idx, &pressed) in states.iter().enumerate() {
        buf[4 + idx] = if pressed { 1 } else { 0 };
    }
    buf
}

/// Builds a 512-byte HID dial push input report (`0x01 0x03 0x00`).
pub fn encode_dial_press_input_report(
    states: &[bool; STREAM_DECK_PLUS_DIALS],
) -> [u8; INPUT_REPORT_LEN] {
    let mut buf = [0u8; INPUT_REPORT_LEN];
    buf[0] = INPUT_REPORT_ID;
    buf[1] = INPUT_CMD_DIAL;
    buf[2..4].copy_from_slice(&((STREAM_DECK_PLUS_DIALS + 1) as u16).to_le_bytes());
    buf[4] = DIAL_TYPE_PRESS;
    for (idx, &pressed) in states.iter().enumerate() {
        buf[5 + idx] = if pressed { 1 } else { 0 };
    }
    buf
}

/// Builds a 512-byte HID dial rotation input report (`0x01 0x03 0x01`).
pub fn encode_dial_rotate_input_report(
    deltas: &[i8; STREAM_DECK_PLUS_DIALS],
) -> [u8; INPUT_REPORT_LEN] {
    let mut buf = [0u8; INPUT_REPORT_LEN];
    buf[0] = INPUT_REPORT_ID;
    buf[1] = INPUT_CMD_DIAL;
    buf[2..4].copy_from_slice(&((STREAM_DECK_PLUS_DIALS + 1) as u16).to_le_bytes());
    buf[4] = DIAL_TYPE_ROTATE;
    for (idx, &ticks) in deltas.iter().enumerate() {
        buf[5 + idx] = ticks as u8;
    }
    buf
}

/// Builds a 512-byte HID touchscreen tap/long-press report (`0x01 0x02 0x01/0x02`).
pub fn encode_touch_tap_input_report(
    long_press: bool,
    x: u16,
    y: u16,
) -> [u8; INPUT_REPORT_LEN] {
    let mut buf = [0u8; INPUT_REPORT_LEN];
    buf[0] = INPUT_REPORT_ID;
    buf[1] = INPUT_CMD_TOUCH;
    buf[2..4].copy_from_slice(&6u16.to_le_bytes());
    buf[4] = if long_press {
        TOUCH_TYPE_LONG_PRESS
    } else {
        TOUCH_TYPE_TAP
    };
    buf[5] = 1; // finger count
    buf[6..8].copy_from_slice(&x.to_le_bytes());
    buf[8..10].copy_from_slice(&y.to_le_bytes());
    buf
}

/// Builds a 512-byte HID touchscreen swipe report (`0x01 0x02 0x03`).
pub fn encode_touch_swipe_input_report(
    x0: u16,
    y0: u16,
    x1: u16,
    y1: u16,
) -> [u8; INPUT_REPORT_LEN] {
    let mut buf = [0u8; INPUT_REPORT_LEN];
    buf[0] = INPUT_REPORT_ID;
    buf[1] = INPUT_CMD_TOUCH;
    buf[2..4].copy_from_slice(&10u16.to_le_bytes());
    buf[4] = TOUCH_TYPE_SWIPE;
    buf[5] = 1;
    buf[6..8].copy_from_slice(&x0.to_le_bytes());
    buf[8..10].copy_from_slice(&y0.to_le_bytes());
    buf[10..12].copy_from_slice(&x1.to_le_bytes());
    buf[12..14].copy_from_slice(&y1.to_le_bytes());
    buf
}

/// Splits a key JPEG image into zero-padded 1024-byte HID output reports (`0x02 0x07`).
pub fn encode_key_image_packets(
    key_index: u8,
    jpeg_bytes: &[u8],
) -> Result<Vec<[u8; OUTPUT_REPORT_LEN]>, ProtocolError> {
    if (key_index as usize) >= STREAM_DECK_PLUS_KEYS {
        return Err(ProtocolError::InvalidKeyIndex(key_index));
    }
    if jpeg_bytes.is_empty() {
        return Err(ProtocolError::EmptyImagePayload);
    }

    let chunks: Vec<&[u8]> = jpeg_bytes.chunks(MAX_KEY_CHUNK_BYTES).collect();
    let total = chunks.len();
    let mut packets = Vec::with_capacity(total);

    for (chunk_idx, chunk) in chunks.into_iter().enumerate() {
        let mut pkt = [0u8; OUTPUT_REPORT_LEN];
        let is_last = u8::from(chunk_idx + 1 == total);
        pkt[0] = OUTPUT_REPORT_ID;
        pkt[1] = OUTPUT_CMD_KEY_IMAGE;
        pkt[2] = key_index;
        pkt[3] = is_last;
        pkt[4..6].copy_from_slice(&(chunk.len() as u16).to_le_bytes());
        pkt[6..8].copy_from_slice(&(chunk_idx as u16).to_le_bytes());
        pkt[KEY_IMAGE_HEADER_LEN..KEY_IMAGE_HEADER_LEN + chunk.len()].copy_from_slice(chunk);
        packets.push(pkt);
    }

    Ok(packets)
}

/// Splits a touch-strip JPEG image into zero-padded 1024-byte HID output reports (`0x02 0x0C`).
pub fn encode_strip_image_packets(
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    jpeg_bytes: &[u8],
) -> Result<Vec<[u8; OUTPUT_REPORT_LEN]>, ProtocolError> {
    if width == 0
        || height == 0
        || (x as u32 + width as u32) > STRIP_WIDTH_PX
        || (y as u32 + height as u32) > STRIP_HEIGHT_PX
    {
        return Err(ProtocolError::InvalidStripRect {
            x,
            y,
            width,
            height,
        });
    }
    if jpeg_bytes.is_empty() {
        return Err(ProtocolError::EmptyImagePayload);
    }

    let chunks: Vec<&[u8]> = jpeg_bytes.chunks(MAX_STRIP_CHUNK_BYTES).collect();
    let total = chunks.len();
    let mut packets = Vec::with_capacity(total);

    for (chunk_idx, chunk) in chunks.into_iter().enumerate() {
        let mut pkt = [0u8; OUTPUT_REPORT_LEN];
        let is_last = u8::from(chunk_idx + 1 == total);
        pkt[0] = OUTPUT_REPORT_ID;
        pkt[1] = OUTPUT_CMD_STRIP_IMAGE;
        pkt[2..4].copy_from_slice(&x.to_le_bytes());
        pkt[4..6].copy_from_slice(&y.to_le_bytes());
        pkt[6..8].copy_from_slice(&width.to_le_bytes());
        pkt[8..10].copy_from_slice(&height.to_le_bytes());
        pkt[10] = is_last;
        pkt[11..13].copy_from_slice(&(chunk_idx as u16).to_le_bytes());
        pkt[13..15].copy_from_slice(&(chunk.len() as u16).to_le_bytes());
        pkt[15] = 0x00; // reserved
        pkt[STRIP_IMAGE_HEADER_LEN..STRIP_IMAGE_HEADER_LEN + chunk.len()].copy_from_slice(chunk);
        packets.push(pkt);
    }

    Ok(packets)
}

/// Decoded Stream Deck + output report chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedOutputPacket<'a> {
    KeyImageChunk {
        key_index: u8,
        is_last: bool,
        chunk_index: u16,
        data: &'a [u8],
    },
    StripImageChunk {
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        is_last: bool,
        chunk_index: u16,
        data: &'a [u8],
    },
    UnknownCommand {
        cmd: u8,
    },
}

/// Parses an outbound 1024-byte HID report (`0x02 0x07` or `0x02 0x0C`).
pub fn parse_output_packet(pkt: &[u8]) -> Result<ParsedOutputPacket<'_>, ProtocolError> {
    if pkt.len() < 8 {
        return Err(ProtocolError::OutputTooShort(pkt.len()));
    }
    if pkt[0] != OUTPUT_REPORT_ID {
        return Err(ProtocolError::InvalidOutputReportId(pkt[0]));
    }

    match pkt[1] {
        OUTPUT_CMD_KEY_IMAGE => {
            let key_index = pkt[2];
            if (key_index as usize) >= STREAM_DECK_PLUS_KEYS {
                return Err(ProtocolError::InvalidKeyIndex(key_index));
            }
            let is_last = pkt[3] != 0;
            let len = u16::from_le_bytes([pkt[4], pkt[5]]) as usize;
            let chunk_index = u16::from_le_bytes([pkt[6], pkt[7]]);
            let end = (KEY_IMAGE_HEADER_LEN + len).min(pkt.len());
            Ok(ParsedOutputPacket::KeyImageChunk {
                key_index,
                is_last,
                chunk_index,
                data: &pkt[KEY_IMAGE_HEADER_LEN..end],
            })
        }
        OUTPUT_CMD_STRIP_IMAGE => {
            if pkt.len() < STRIP_IMAGE_HEADER_LEN {
                return Err(ProtocolError::OutputTooShort(pkt.len()));
            }
            let x = u16::from_le_bytes([pkt[2], pkt[3]]);
            let y = u16::from_le_bytes([pkt[4], pkt[5]]);
            let width = u16::from_le_bytes([pkt[6], pkt[7]]);
            let height = u16::from_le_bytes([pkt[8], pkt[9]]);
            let is_last = pkt[10] != 0;
            let chunk_index = u16::from_le_bytes([pkt[11], pkt[12]]);
            let len = u16::from_le_bytes([pkt[13], pkt[14]]) as usize;
            let end = (STRIP_IMAGE_HEADER_LEN + len).min(pkt.len());
            Ok(ParsedOutputPacket::StripImageChunk {
                x,
                y,
                width,
                height,
                is_last,
                chunk_index,
                data: &pkt[STRIP_IMAGE_HEADER_LEN..end],
            })
        }
        other => Ok(ParsedOutputPacket::UnknownCommand { cmd: other }),
    }
}

pub fn feature_set_brightness(percent: u8) -> [u8; FEATURE_REPORT_LEN] {
    let mut buf = [0u8; FEATURE_REPORT_LEN];
    buf[0] = FEATURE_CMD_REPORT_ID;
    buf[1] = FEATURE_SUB_BRIGHTNESS;
    buf[2] = percent.min(100);
    buf
}

pub fn feature_reset_to_logo() -> [u8; FEATURE_REPORT_LEN] {
    let mut buf = [0u8; FEATURE_REPORT_LEN];
    buf[0] = FEATURE_CMD_REPORT_ID;
    buf[1] = FEATURE_SUB_RESET;
    buf
}

pub fn parse_ascii_feature(buf: &[u8], offset: usize) -> String {
    if buf.len() <= offset {
        return String::new();
    }
    let slice = &buf[offset..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).trim().to_string()
}

pub fn encode_ascii_feature(report_id: u8, offset: usize, text: &str) -> [u8; FEATURE_REPORT_LEN] {
    let mut buf = [0u8; FEATURE_REPORT_LEN];
    buf[0] = report_id;
    let bytes = text.as_bytes();
    let max_copy = FEATURE_REPORT_LEN.saturating_sub(offset + 1);
    let copy_len = bytes.len().min(max_copy);
    if copy_len > 0 {
        buf[offset..offset + copy_len].copy_from_slice(&bytes[..copy_len]);
    }
    buf
}
