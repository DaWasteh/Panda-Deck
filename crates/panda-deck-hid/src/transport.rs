use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use hidapi::{HidApi, HidDevice};
use image::{ImageFormat, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::catalog::{lookup_elgato_pid, DeviceSpec, ElgatoModel, ELGATO_VID, STREAM_DECK_PLUS_SPEC};
use crate::protocol::{
    encode_ascii_feature, encode_dial_press_input_report, encode_dial_rotate_input_report,
    encode_keys_input_report, encode_touch_swipe_input_report, encode_touch_tap_input_report,
    parse_output_packet, ParsedOutputPacket, ProtocolError, FEATURE_CMD_REPORT_ID,
    FEATURE_GET_FIRMWARE_ID, FEATURE_GET_SERIAL_ID, FEATURE_REPORT_LEN, FEATURE_SUB_BRIGHTNESS,
    FEATURE_SUB_RESET, INPUT_REPORT_LEN, KEY_HEIGHT_PX, KEY_WIDTH_PX, STREAM_DECK_PLUS_DIALS,
    STREAM_DECK_PLUS_KEYS, STRIP_HEIGHT_PX, STRIP_WIDTH_PX,
};

#[derive(Debug, Error)]
pub enum HidTransportError {
    #[error("HID API error: {0}")]
    HidApi(#[from] hidapi::HidError),
    #[error("protocol error: {0}")]
    Protocol(#[from] ProtocolError),
    #[error("no matching Elgato Stream Deck HID device found")]
    DeviceNotFound,
    #[error("image decode error: {0}")]
    ImageDecode(String),
    #[error("internal transport lock poisoned")]
    LockPoisoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HidPacketDirection {
    In,
    Out,
    Feature,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HidPacketLogEntry {
    pub timestamp_ms: u64,
    pub direction: HidPacketDirection,
    pub command_label: String,
    pub summary: String,
    pub bytes_hex_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedHidDevice {
    pub vid: u16,
    pub pid: u16,
    pub model: ElgatoModel,
    pub product_name: String,
    pub serial_number: String,
    pub path: String,
    pub interface_number: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransportInfo {
    pub name: String,
    pub spec: DeviceSpec,
    pub serial: String,
    pub is_virtual: bool,
}

/// Abstract HID transport trait enabling physical USB HID or the byte-exact virtual simulator.
pub trait HidTransport: Send {
    fn info(&self) -> TransportInfo;
    fn read_input(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<usize, HidTransportError>;
    fn write_output(&mut self, packet: &[u8]) -> Result<usize, HidTransportError>;
    fn send_feature(&mut self, report: &[u8]) -> Result<(), HidTransportError>;
    fn get_feature(&mut self, buf: &mut [u8]) -> Result<usize, HidTransportError>;
    fn is_virtual(&self) -> bool;
}

/// Enumerates all connected Elgato HID devices via `hidapi` (`linux-static-hidraw` on Linux).
pub fn enumerate_elgato_hid_devices() -> Result<Vec<DetectedHidDevice>, HidTransportError> {
    let api = HidApi::new()?;
    let mut devices = Vec::new();
    for info in api.device_list() {
        if info.vendor_id() != ELGATO_VID {
            continue;
        }
        let pid = info.product_id();
        let model = lookup_elgato_pid(pid)
            .map(|s| s.model)
            .unwrap_or(ElgatoModel::Unknown(pid));
        devices.push(DetectedHidDevice {
            vid: info.vendor_id(),
            pid,
            model,
            product_name: info
                .product_string()
                .unwrap_or(model.display_name())
                .to_string(),
            serial_number: info.serial_number().unwrap_or_default().to_string(),
            path: info.path().to_string_lossy().to_string(),
            interface_number: info.interface_number(),
        });
    }
    Ok(devices)
}

/// Physical USB HID transport backed by `hidapi::HidDevice`.
pub struct PhysicalHidTransport {
    device: HidDevice,
    info: TransportInfo,
}

impl PhysicalHidTransport {
    pub fn open_first_stream_deck_plus() -> Result<Self, HidTransportError> {
        let api = HidApi::new()?;
        for dev in api.device_list() {
            if dev.vendor_id() == ELGATO_VID && dev.product_id() == STREAM_DECK_PLUS_SPEC.pid {
                let serial = dev.serial_number().unwrap_or_default().to_string();
                let opened = dev.open_device(&api)?;
                opened.set_blocking_mode(false)?;
                return Ok(Self {
                    device: opened,
                    info: TransportInfo {
                        name: STREAM_DECK_PLUS_SPEC.model.display_name().to_string(),
                        spec: STREAM_DECK_PLUS_SPEC,
                        serial,
                        is_virtual: false,
                    },
                });
            }
        }
        Err(HidTransportError::DeviceNotFound)
    }

    pub fn open_by_serial(pid: u16, serial: Option<&str>) -> Result<Self, HidTransportError> {
        let api = HidApi::new()?;
        let spec = lookup_elgato_pid(pid).ok_or(HidTransportError::DeviceNotFound)?;
        for dev in api.device_list() {
            if dev.vendor_id() == ELGATO_VID && dev.product_id() == pid {
                let dev_serial = dev.serial_number().unwrap_or_default().to_string();
                if let Some(target) = serial {
                    if dev_serial != target {
                        continue;
                    }
                }
                let opened = dev.open_device(&api)?;
                opened.set_blocking_mode(false)?;
                return Ok(Self {
                    device: opened,
                    info: TransportInfo {
                        name: spec.model.display_name().to_string(),
                        spec,
                        serial: dev_serial,
                        is_virtual: false,
                    },
                });
            }
        }
        Err(HidTransportError::DeviceNotFound)
    }
}

impl HidTransport for PhysicalHidTransport {
    fn info(&self) -> TransportInfo {
        self.info.clone()
    }

    fn read_input(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<usize, HidTransportError> {
        Ok(self.device.read_timeout(buf, timeout_ms)?)
    }

    fn write_output(&mut self, packet: &[u8]) -> Result<usize, HidTransportError> {
        Ok(self.device.write(packet)?)
    }

    fn send_feature(&mut self, report: &[u8]) -> Result<(), HidTransportError> {
        self.device.send_feature_report(report)?;
        Ok(())
    }

    fn get_feature(&mut self, buf: &mut [u8]) -> Result<usize, HidTransportError> {
        Ok(self.device.get_feature_report(buf)?)
    }

    fn is_virtual(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone)]
struct PendingStripTransfer {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    expected_chunk_index: u16,
    data: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
struct PendingKeyTransfer {
    expected_chunk_index: u16,
    data: Vec<u8>,
}

/// Snapshot of the byte-exact Virtual Stream Deck + hardware framebuffer and telemetry.
#[derive(Debug, Clone)]
pub struct VirtualDeviceSnapshot {
    pub keys: Vec<RgbaImage>,
    pub strip: RgbaImage,
    pub brightness: u8,
    pub reset_count: u32,
    pub firmware_version: String,
    pub serial_number: String,
    pub key_pressed: [bool; STREAM_DECK_PLUS_KEYS],
    pub dial_pressed: [bool; STREAM_DECK_PLUS_DIALS],
    pub packet_log: Vec<HidPacketLogEntry>,
}

struct VirtualDeviceState {
    keys: [RgbaImage; STREAM_DECK_PLUS_KEYS],
    strip: RgbaImage,
    brightness: u8,
    reset_count: u32,
    firmware_version: String,
    serial_number: String,
    in_queue: VecDeque<[u8; INPUT_REPORT_LEN]>,
    pending_keys: [PendingKeyTransfer; STREAM_DECK_PLUS_KEYS],
    pending_strip: Option<PendingStripTransfer>,
    key_pressed: [bool; STREAM_DECK_PLUS_KEYS],
    dial_pressed: [bool; STREAM_DECK_PLUS_DIALS],
    packet_log: VecDeque<HidPacketLogEntry>,
}

impl VirtualDeviceState {
    fn new(serial: &str) -> Self {
        let blank_key = || RgbaImage::from_pixel(KEY_WIDTH_PX, KEY_HEIGHT_PX, Rgba([12, 14, 20, 255]));
        Self {
            keys: std::array::from_fn(|_| blank_key()),
            strip: RgbaImage::from_pixel(STRIP_WIDTH_PX, STRIP_HEIGHT_PX, Rgba([14, 16, 24, 255])),
            brightness: 80,
            reset_count: 0,
            firmware_version: "1.0.3.201 (PandaVSD)".to_string(),
            serial_number: serial.to_string(),
            in_queue: VecDeque::new(),
            pending_keys: std::array::from_fn(|_| PendingKeyTransfer::default()),
            pending_strip: None,
            key_pressed: [false; STREAM_DECK_PLUS_KEYS],
            dial_pressed: [false; STREAM_DECK_PLUS_DIALS],
            packet_log: VecDeque::with_capacity(200),
        }
    }

    fn log_packet(&mut self, direction: HidPacketDirection, cmd: &str, summary: String, bytes: &[u8]) {
        let preview_len = bytes.len().min(16);
        let hex = bytes[..preview_len]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        if self.packet_log.len() >= 180 {
            self.packet_log.pop_front();
        }
        self.packet_log.push_back(HidPacketLogEntry {
            timestamp_ms: now_ms(),
            direction,
            command_label: cmd.to_string(),
            summary,
            bytes_hex_preview: hex,
        });
    }
}

/// Thread-safe handle to inject physical hardware interactions and read live decoded hardware framebuffers.
#[derive(Clone)]
pub struct VirtualDeviceHandle {
    state: Arc<Mutex<VirtualDeviceState>>,
}

impl VirtualDeviceHandle {
    pub fn inject_key_press(&self, key: u8, down: bool) {
        let idx = key as usize;
        if idx >= STREAM_DECK_PLUS_KEYS {
            return;
        }
        if let Ok(mut st) = self.state.lock() {
            st.key_pressed[idx] = down;
            let report = encode_keys_input_report(&st.key_pressed);
            st.log_packet(
                HidPacketDirection::In,
                "0x01 0x00 KEY",
                format!("Key {key} {}", if down { "DOWN" } else { "UP" }),
                &report[..12],
            );
            st.in_queue.push_back(report);
        }
    }

    pub fn inject_dial_press(&self, dial: u8, down: bool) {
        let idx = dial as usize;
        if idx >= STREAM_DECK_PLUS_DIALS {
            return;
        }
        if let Ok(mut st) = self.state.lock() {
            st.dial_pressed[idx] = down;
            let report = encode_dial_press_input_report(&st.dial_pressed);
            st.log_packet(
                HidPacketDirection::In,
                "0x01 0x03 DIAL_BTN",
                format!("Dial {dial} {}", if down { "DOWN" } else { "UP" }),
                &report[..9],
            );
            st.in_queue.push_back(report);
        }
    }

    pub fn inject_dial_rotate(&self, dial: u8, ticks: i8) {
        let idx = dial as usize;
        if idx >= STREAM_DECK_PLUS_DIALS || ticks == 0 {
            return;
        }
        let mut deltas = [0i8; STREAM_DECK_PLUS_DIALS];
        deltas[idx] = ticks;
        let report = encode_dial_rotate_input_report(&deltas);
        if let Ok(mut st) = self.state.lock() {
            st.log_packet(
                HidPacketDirection::In,
                "0x01 0x03 DIAL_ROT",
                format!("Dial {dial} ticks={ticks:+}"),
                &report[..9],
            );
            st.in_queue.push_back(report);
        }
    }

    pub fn inject_touch_tap(&self, x: u16, y: u16, long_press: bool) {
        let report = encode_touch_tap_input_report(long_press, x, y);
        if let Ok(mut st) = self.state.lock() {
            st.log_packet(
                HidPacketDirection::In,
                if long_press {
                    "0x01 0x02 LONG_TAP"
                } else {
                    "0x01 0x02 TAP"
                },
                format!("Touch ({x}, {y})"),
                &report[..10],
            );
            st.in_queue.push_back(report);
        }
    }

    pub fn inject_touch_swipe(&self, x0: u16, y0: u16, x1: u16, y1: u16) {
        let report = encode_touch_swipe_input_report(x0, y0, x1, y1);
        if let Ok(mut st) = self.state.lock() {
            st.log_packet(
                HidPacketDirection::In,
                "0x01 0x02 SWIPE",
                format!("Swipe ({x0},{y0}) -> ({x1},{y1})"),
                &report[..14],
            );
            st.in_queue.push_back(report);
        }
    }

    pub fn snapshot(&self) -> Result<VirtualDeviceSnapshot, HidTransportError> {
        let st = self
            .state
            .lock()
            .map_err(|_| HidTransportError::LockPoisoned)?;
        Ok(VirtualDeviceSnapshot {
            keys: st.keys.to_vec(),
            strip: st.strip.clone(),
            brightness: st.brightness,
            reset_count: st.reset_count,
            firmware_version: st.firmware_version.clone(),
            serial_number: st.serial_number.clone(),
            key_pressed: st.key_pressed,
            dial_pressed: st.dial_pressed,
            packet_log: st.packet_log.iter().cloned().collect(),
        })
    }
}

/// Byte-accurate Stream Deck + HID device emulator.
/// Decodes real outbound 1024-byte HID chunk transfers (`0x02 0x07` & `0x02 0x0C`) back into images
/// and emits real 512-byte HID input reports (`0x01`) for keys, dials, and touch strip gestures.
pub struct VirtualStreamDeckPlus {
    state: Arc<Mutex<VirtualDeviceState>>,
    info: TransportInfo,
}

impl VirtualStreamDeckPlus {
    pub fn new(serial: impl Into<String>) -> (Self, VirtualDeviceHandle) {
        let serial_str = serial.into();
        let state = Arc::new(Mutex::new(VirtualDeviceState::new(&serial_str)));
        let handle = VirtualDeviceHandle {
            state: Arc::clone(&state),
        };
        let transport = Self {
            state,
            info: TransportInfo {
                name: format!("{} (Virtual Simulator)", STREAM_DECK_PLUS_SPEC.model.display_name()),
                spec: STREAM_DECK_PLUS_SPEC,
                serial: serial_str,
                is_virtual: true,
            },
        };
        (transport, handle)
    }
}

impl HidTransport for VirtualStreamDeckPlus {
    fn info(&self) -> TransportInfo {
        self.info.clone()
    }

    fn read_input(&mut self, buf: &mut [u8], _timeout_ms: i32) -> Result<usize, HidTransportError> {
        let mut st = self
            .state
            .lock()
            .map_err(|_| HidTransportError::LockPoisoned)?;
        if let Some(pkt) = st.in_queue.pop_front() {
            let n = pkt.len().min(buf.len());
            buf[..n].copy_from_slice(&pkt[..n]);
            Ok(n)
        } else {
            Ok(0)
        }
    }

    fn write_output(&mut self, packet: &[u8]) -> Result<usize, HidTransportError> {
        let parsed = parse_output_packet(packet)?;
        let mut st = self
            .state
            .lock()
            .map_err(|_| HidTransportError::LockPoisoned)?;

        match parsed {
            ParsedOutputPacket::KeyImageChunk {
                key_index,
                is_last,
                chunk_index,
                data,
            } => {
                let idx = key_index as usize;
                if chunk_index == 0 {
                    st.pending_keys[idx].data.clear();
                    st.pending_keys[idx].expected_chunk_index = 0;
                }
                if chunk_index == st.pending_keys[idx].expected_chunk_index {
                    st.pending_keys[idx].data.extend_from_slice(data);
                    st.pending_keys[idx].expected_chunk_index += 1;
                }
                if is_last {
                    let full_jpeg = std::mem::take(&mut st.pending_keys[idx].data);
                    st.pending_keys[idx].expected_chunk_index = 0;
                    let decoded = image::load_from_memory_with_format(&full_jpeg, ImageFormat::Jpeg)
                        .map_err(|e| HidTransportError::ImageDecode(e.to_string()))?
                        .to_rgba8();
                    st.log_packet(
                        HidPacketDirection::Out,
                        "0x02 0x07 KEY_IMG",
                        format!(
                            "Key {key_index} {}x{} ({} B, {} chunks)",
                            decoded.width(),
                            decoded.height(),
                            full_jpeg.len(),
                            chunk_index + 1
                        ),
                        packet,
                    );
                    st.keys[idx] = decoded;
                }
            }
            ParsedOutputPacket::StripImageChunk {
                x,
                y,
                width,
                height,
                is_last,
                chunk_index,
                data,
            } => {
                if chunk_index == 0 || st.pending_strip.is_none() {
                    st.pending_strip = Some(PendingStripTransfer {
                        x,
                        y,
                        width,
                        height,
                        expected_chunk_index: 0,
                        data: Vec::new(),
                    });
                }
                if let Some(ref mut transfer) = st.pending_strip {
                    if chunk_index == transfer.expected_chunk_index {
                        transfer.data.extend_from_slice(data);
                        transfer.expected_chunk_index += 1;
                    }
                }
                if is_last {
                    if let Some(transfer) = st.pending_strip.take() {
                        let decoded = image::load_from_memory_with_format(
                            &transfer.data,
                            ImageFormat::Jpeg,
                        )
                        .map_err(|e| HidTransportError::ImageDecode(e.to_string()))?
                        .to_rgba8();
                        let copy_w = decoded.width().min(STRIP_WIDTH_PX.saturating_sub(transfer.x as u32));
                        let copy_h = decoded.height().min(STRIP_HEIGHT_PX.saturating_sub(transfer.y as u32));
                        for py in 0..copy_h {
                            for px in 0..copy_w {
                                let pixel = *decoded.get_pixel(px, py);
                                st.strip.put_pixel(
                                    transfer.x as u32 + px,
                                    transfer.y as u32 + py,
                                    pixel,
                                );
                            }
                        }
                        st.log_packet(
                            HidPacketDirection::Out,
                            "0x02 0x0C STRIP_IMG",
                            format!(
                                "Strip ({},{}) {}x{} ({} B, {} chunks)",
                                transfer.x,
                                transfer.y,
                                transfer.width,
                                transfer.height,
                                transfer.data.len(),
                                chunk_index + 1
                            ),
                            packet,
                        );
                    }
                }
            }
            ParsedOutputPacket::UnknownCommand { cmd } => {
                st.log_packet(
                    HidPacketDirection::Out,
                    "0x02 UNKNOWN",
                    format!("Unknown output cmd 0x{cmd:02X}"),
                    packet,
                );
            }
        }
        Ok(packet.len())
    }

    fn send_feature(&mut self, report: &[u8]) -> Result<(), HidTransportError> {
        let mut st = self
            .state
            .lock()
            .map_err(|_| HidTransportError::LockPoisoned)?;
        if report.len() >= 3 && report[0] == FEATURE_CMD_REPORT_ID {
            match report[1] {
                FEATURE_SUB_BRIGHTNESS => {
                    st.brightness = report[2].min(100);
                    let summary = format!("Brightness -> {}%", st.brightness);
                    st.log_packet(
                        HidPacketDirection::Feature,
                        "0x03 0x08 BRIGHTNESS",
                        summary,
                        report,
                    );
                }
                FEATURE_SUB_RESET => {
                    st.reset_count += 1;
                    for k in &mut st.keys {
                        *k = RgbaImage::from_pixel(KEY_WIDTH_PX, KEY_HEIGHT_PX, Rgba([10, 12, 18, 255]));
                    }
                    st.strip = RgbaImage::from_pixel(STRIP_WIDTH_PX, STRIP_HEIGHT_PX, Rgba([12, 14, 22, 255]));
                    let summary = format!("Reset to logo (#{})", st.reset_count);
                    st.log_packet(
                        HidPacketDirection::Feature,
                        "0x03 0x02 RESET",
                        summary,
                        report,
                    );
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn get_feature(&mut self, buf: &mut [u8]) -> Result<usize, HidTransportError> {
        if buf.is_empty() {
            return Ok(0);
        }
        let st = self
            .state
            .lock()
            .map_err(|_| HidTransportError::LockPoisoned)?;
        let report_id = buf[0];
        let encoded = match report_id {
            FEATURE_GET_FIRMWARE_ID => encode_ascii_feature(FEATURE_GET_FIRMWARE_ID, 6, &st.firmware_version),
            FEATURE_GET_SERIAL_ID => encode_ascii_feature(FEATURE_GET_SERIAL_ID, 2, &st.serial_number),
            other => [other; FEATURE_REPORT_LEN],
        };
        let n = encoded.len().min(buf.len());
        buf[..n].copy_from_slice(&encoded[..n]);
        Ok(n)
    }

    fn is_virtual(&self) -> bool {
        true
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
