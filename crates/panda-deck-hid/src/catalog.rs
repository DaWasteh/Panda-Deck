use serde::{Deserialize, Serialize};

/// Elgato Systems USB Vendor ID.
pub const ELGATO_VID: u16 = 0x0FD9;

/// Known Elgato hardware models discovered in clean-room inspection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ElgatoModel {
    StreamDeckPlus,
    StreamDeckMk2,
    StreamDeckOriginalV2,
    StreamDeckXl,
    StreamDeckXlV2,
    StreamDeckMini,
    StreamDeckMiniV2,
    StreamDeckNeo,
    StreamDeckPedal,
    FacecamPro,
    Unknown(u16),
}

impl ElgatoModel {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::StreamDeckPlus => "Elgato Stream Deck +",
            Self::StreamDeckMk2 => "Elgato Stream Deck MK.2",
            Self::StreamDeckOriginalV2 => "Elgato Stream Deck (v2)",
            Self::StreamDeckXl => "Elgato Stream Deck XL",
            Self::StreamDeckXlV2 => "Elgato Stream Deck XL (v2)",
            Self::StreamDeckMini => "Elgato Stream Deck Mini",
            Self::StreamDeckMiniV2 => "Elgato Stream Deck Mini (v2)",
            Self::StreamDeckNeo => "Elgato Stream Deck Neo",
            Self::StreamDeckPedal => "Elgato Stream Deck Pedal",
            Self::FacecamPro => "Elgato Facecam Pro",
            Self::Unknown(_) => "Unknown Elgato Device",
        }
    }

    pub fn elgato_model_code(&self) -> &'static str {
        match self {
            Self::StreamDeckPlus => "20GBD9901",
            Self::StreamDeckMk2 => "20GBA9901",
            Self::StreamDeckOriginalV2 => "20GAA9902",
            Self::StreamDeckXl | Self::StreamDeckXlV2 => "20GAT9901",
            Self::StreamDeckMini | Self::StreamDeckMiniV2 => "20GAI9901",
            Self::StreamDeckNeo => "20GBJ9901",
            Self::StreamDeckPedal => "20GBF9901",
            Self::FacecamPro => "20WAB9901",
            Self::Unknown(_) => "UNKNOWN",
        }
    }
}

/// Image format expected by device LCD panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceImageFormat {
    Jpeg,
    Bmp,
    None,
}

/// Hardware layout specification for a Stream Deck model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSpec {
    pub model: ElgatoModel,
    pub pid: u16,
    pub cols: u8,
    pub rows: u8,
    pub key_count: u8,
    pub key_px: u16,
    pub dial_count: u8,
    pub strip_size: Option<(u16, u16)>,
    pub image_format: DeviceImageFormat,
    pub rotation_deg: u16,
    pub flip_h: bool,
    pub flip_v: bool,
}

pub const STREAM_DECK_PLUS_SPEC: DeviceSpec = DeviceSpec {
    model: ElgatoModel::StreamDeckPlus,
    pid: 0x0084,
    cols: 4,
    rows: 2,
    key_count: 8,
    key_px: 120,
    dial_count: 4,
    strip_size: Some((800, 100)),
    image_format: DeviceImageFormat::Jpeg,
    rotation_deg: 0,
    flip_h: false,
    flip_v: false,
};

/// Looks up hardware specifications by USB Product ID (assuming VID `0x0FD9`).
pub fn lookup_elgato_pid(pid: u16) -> Option<DeviceSpec> {
    match pid {
        0x0084 => Some(STREAM_DECK_PLUS_SPEC),
        0x0080 => Some(DeviceSpec {
            model: ElgatoModel::StreamDeckMk2,
            pid,
            cols: 5,
            rows: 3,
            key_count: 15,
            key_px: 72,
            dial_count: 0,
            strip_size: None,
            image_format: DeviceImageFormat::Jpeg,
            rotation_deg: 180,
            flip_h: false,
            flip_v: false,
        }),
        0x006D => Some(DeviceSpec {
            model: ElgatoModel::StreamDeckOriginalV2,
            pid,
            cols: 5,
            rows: 3,
            key_count: 15,
            key_px: 72,
            dial_count: 0,
            strip_size: None,
            image_format: DeviceImageFormat::Jpeg,
            rotation_deg: 180,
            flip_h: false,
            flip_v: false,
        }),
        0x006C | 0x008F => Some(DeviceSpec {
            model: if pid == 0x008F {
                ElgatoModel::StreamDeckXlV2
            } else {
                ElgatoModel::StreamDeckXl
            },
            pid,
            cols: 8,
            rows: 4,
            key_count: 32,
            key_px: 96,
            dial_count: 0,
            strip_size: None,
            image_format: DeviceImageFormat::Jpeg,
            rotation_deg: 180,
            flip_h: false,
            flip_v: false,
        }),
        0x0063 | 0x0090 => Some(DeviceSpec {
            model: if pid == 0x0090 {
                ElgatoModel::StreamDeckMiniV2
            } else {
                ElgatoModel::StreamDeckMini
            },
            pid,
            cols: 3,
            rows: 2,
            key_count: 6,
            key_px: 80,
            dial_count: 0,
            strip_size: None,
            image_format: DeviceImageFormat::Bmp,
            rotation_deg: 90,
            flip_h: false,
            flip_v: true,
        }),
        0x009A => Some(DeviceSpec {
            model: ElgatoModel::StreamDeckNeo,
            pid,
            cols: 4,
            rows: 2,
            key_count: 8,
            key_px: 96,
            dial_count: 0,
            strip_size: Some((248, 58)),
            image_format: DeviceImageFormat::Jpeg,
            rotation_deg: 0,
            flip_h: false,
            flip_v: false,
        }),
        0x0086 => Some(DeviceSpec {
            model: ElgatoModel::StreamDeckPedal,
            pid,
            cols: 3,
            rows: 1,
            key_count: 3,
            key_px: 0,
            dial_count: 0,
            strip_size: None,
            image_format: DeviceImageFormat::None,
            rotation_deg: 0,
            flip_h: false,
            flip_v: false,
        }),
        0x0079 => Some(DeviceSpec {
            model: ElgatoModel::FacecamPro,
            pid,
            cols: 0,
            rows: 0,
            key_count: 0,
            key_px: 0,
            dial_count: 0,
            strip_size: None,
            image_format: DeviceImageFormat::None,
            rotation_deg: 0,
            flip_h: false,
            flip_v: false,
        }),
        _ => None,
    }
}
