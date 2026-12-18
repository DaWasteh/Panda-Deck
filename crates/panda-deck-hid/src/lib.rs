pub mod catalog;
pub mod driver;
pub mod protocol;
pub mod renderer;
pub mod transport;

pub use catalog::{lookup_elgato_pid, DeviceSpec, ElgatoModel, ELGATO_VID, STREAM_DECK_PLUS_SPEC};
pub use driver::StreamDeckDriver;
pub use protocol::{
    HardwareEvent, InputParserState, ProtocolError, KEY_HEIGHT_PX, KEY_WIDTH_PX,
    STREAM_DECK_PLUS_DIALS, STREAM_DECK_PLUS_KEYS, STRIP_HEIGHT_PX, STRIP_WIDTH_PX,
    STRIP_ZONE_WIDTH_PX,
};
pub use renderer::{DialStripCardSpec, DialStripLayout, HardwareRenderer, KeyIconKind, KeyVisualSpec};
pub use transport::{
    enumerate_elgato_hid_devices, DetectedHidDevice, HidPacketDirection, HidPacketLogEntry,
    HidTransport, HidTransportError, PhysicalHidTransport, TransportInfo, VirtualDeviceHandle,
    VirtualDeviceSnapshot, VirtualStreamDeckPlus,
};
