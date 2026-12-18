pub mod camera_v4l2;
pub mod hardware_topology;
pub mod input_synth;
pub mod mpris_media;
pub mod obs_ws;
pub mod pulse_mixer;
pub mod soundboard;
pub mod system_actions;
pub mod twitch;

pub use camera_v4l2::{CameraControlBounds, CameraController, LinuxV4l2Backend, MockV4l2Backend, V4l2Backend};
pub use hardware_topology::{
    scan_linux_hardware_topology, DevicePermissionStatus, HardwareDiagnosticsReport, UsbNodeInfo,
};
pub use input_synth::{map_key_name, query_active_x11_window_class, InputBackendKind, InputSynthesizer};
pub use mpris_media::MprisController;
pub use obs_ws::{compute_obs_auth, ObsClient};
pub use pulse_mixer::{
    detect_discord_ipc_socket, AudioDeviceInfo, AudioStreamInfo, PulseMixer, PulseSnapshot,
};
pub use soundboard::{decode_audio_file_stereo_44k, synthesize_preset, SoundboardEngine};
pub use system_actions::{close_active_window, launch_app, open_url_in_browser};
pub use twitch::{TwitchClient, TwitchClipResponse, TwitchCredentials};
