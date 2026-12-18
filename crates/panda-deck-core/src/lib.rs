pub mod elgato_import;
pub mod model;
pub mod navigator;
pub mod preset;
pub mod storage;

pub use elgato_import::{import_sd_profile, ImportError};
pub use model::{
    ActionCategory, ActionKind, AppConfig, AudioTargetMatcher, CameraControlParam,
    DiscordControlKind, DialSlot, EncoderBinding, KeySlot, MediaAction, MultiActionStep,
    ObsAction, ObsSceneTarget, Page, Profile, SoundboardMode,
};
pub use navigator::{
    CameraRuntimeState, ExecutionCommand, MediaRuntimeState, Navigator, ObsRuntimeState,
    RuntimeOverlayState, SdkInputEvent, SdkSlotOverride, TimerRuntimeState,
};
pub use preset::{action_library_catalog, create_default_config, create_default_starter_profile, ActionTemplate};
pub use storage::{
    export_profile_json, import_profile_json, load_or_init_config, resolve_config_dir,
    save_config, StorageError,
};
