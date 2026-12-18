use std::collections::HashMap;
use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::{Arc, Mutex};

use panda_deck_core::{CameraControlParam, CameraRuntimeState};

// Linux videodev2.h control IDs & ioctl codes (x86_64/aarch64)
const V4L2_CID_BRIGHTNESS: u32 = 0x0098_0900;
const V4L2_CID_CONTRAST: u32 = 0x0098_0901;
const V4L2_CID_SATURATION: u32 = 0x0098_0902;
const V4L2_CID_AUTO_WHITE_BALANCE: u32 = 0x0098_090C;
const V4L2_CID_GAIN: u32 = 0x0098_0913;
const V4L2_CID_WHITE_BALANCE_TEMPERATURE: u32 = 0x0098_091A;
const V4L2_CID_EXPOSURE_AUTO: u32 = 0x009A_0901;
const V4L2_CID_EXPOSURE_ABSOLUTE: u32 = 0x009A_0902;
const V4L2_CID_PAN_ABSOLUTE: u32 = 0x009A_0908;
const V4L2_CID_TILT_ABSOLUTE: u32 = 0x009A_0909;
const V4L2_CID_FOCUS_ABSOLUTE: u32 = 0x009A_090A;
const V4L2_CID_FOCUS_AUTO: u32 = 0x009A_090C;
const V4L2_CID_ZOOM_ABSOLUTE: u32 = 0x009A_090D;

// _IOWR('V', 27, struct v4l2_control) = 0xC008_561B (G_CTRL)
// _IOWR('V', 28, struct v4l2_control) = 0xC008_561C (S_CTRL)
// _IOWR('V', 36, struct v4l2_queryctrl) = 0xC044_5624 (QUERYCTRL)
const VIDIOC_G_CTRL: libc::c_ulong = 0xC008_561B;
const VIDIOC_S_CTRL: libc::c_ulong = 0xC008_561C;
const VIDIOC_QUERYCTRL: libc::c_ulong = 0xC044_5624;

#[repr(C)]
struct V4l2Control {
    id: u32,
    value: i32,
}

#[repr(C)]
struct V4l2QueryCtrl {
    id: u32,
    type_: u32,
    name: [u8; 32],
    minimum: i32,
    maximum: i32,
    step: i32,
    default_value: i32,
    flags: u32,
    reserved: [u32; 2],
}

#[derive(Debug, Clone)]
pub struct CameraControlBounds {
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub default_value: i32,
    pub is_auto: bool,
}

pub trait V4l2Backend: Send + Sync {
    fn is_physical(&self) -> bool;
    fn read_all(&self) -> HashMap<CameraControlParam, CameraControlBounds>;
    fn write_param(&self, param: CameraControlParam, value: i32) -> Result<i32, String>;
    fn set_auto(&self, param: CameraControlParam, auto_enabled: bool) -> Result<bool, String>;
}

/// Pure-Rust Linux V4L2 camera backend (works with Elgato Facecam Pro `0FD9:0079` UVC controls).
pub struct LinuxV4l2Backend {
    device_path: String,
}

impl LinuxV4l2Backend {
    pub fn open_if_exists(device_path: &str) -> Option<Self> {
        if Path::new(device_path).exists() && OpenOptions::new().read(true).write(true).open(device_path).is_ok() {
            Some(Self {
                device_path: device_path.to_string(),
            })
        } else {
            None
        }
    }

    fn query_and_get(&self, fd: i32, cid: u32) -> Option<(i32, i32, i32, i32)> {
        let mut q = V4l2QueryCtrl {
            id: cid,
            type_: 0,
            name: [0; 32],
            minimum: 0,
            maximum: 100,
            step: 1,
            default_value: 50,
            flags: 0,
            reserved: [0; 2],
        };
        let mut c = V4l2Control { id: cid, value: 0 };
        unsafe {
            if libc::ioctl(fd, VIDIOC_QUERYCTRL, &mut q) < 0 {
                return None;
            }
            if libc::ioctl(fd, VIDIOC_G_CTRL, &mut c) < 0 {
                return None;
            }
        }
        Some((c.value, q.minimum, q.maximum, q.default_value))
    }

    fn set_cid(&self, fd: i32, cid: u32, val: i32) -> Result<i32, String> {
        let mut c = V4l2Control { id: cid, value: val };
        let rc = unsafe { libc::ioctl(fd, VIDIOC_S_CTRL, &mut c) };
        if rc < 0 {
            Err(format!("V4L2 S_CTRL 0x{cid:x}={val} failed"))
        } else {
            Ok(c.value)
        }
    }
}

impl V4l2Backend for LinuxV4l2Backend {
    fn is_physical(&self) -> bool {
        true
    }

    fn read_all(&self) -> HashMap<CameraControlParam, CameraControlBounds> {
        let mut map = HashMap::new();
        let Ok(file) = OpenOptions::new().read(true).write(true).open(&self.device_path) else {
            return map;
        };
        let fd = file.as_raw_fd();
        for param in all_params() {
            let cid = param_to_cid(*param);
            if let Some((value, min, max, default_value)) = self.query_and_get(fd, cid) {
                let is_auto = param_to_auto_cid(*param)
                    .and_then(|acid| self.query_and_get(fd, acid))
                    .map(|(v, _, _, _)| v != 0 && v != 1) // V4L2 exposure auto uses 3=AperturePriority
                    .unwrap_or(false);
                map.insert(
                    *param,
                    CameraControlBounds {
                        value,
                        min,
                        max,
                        default_value,
                        is_auto,
                    },
                );
            }
        }
        map
    }

    fn write_param(&self, param: CameraControlParam, value: i32) -> Result<i32, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.device_path)
            .map_err(|e| e.to_string())?;
        let fd = file.as_raw_fd();
        // Switch off auto mode first if setting manual Exposure/WB/Focus
        if let Some(acid) = param_to_auto_cid(param) {
            let manual_val = if param == CameraControlParam::Exposure { 1 } else { 0 };
            let _ = self.set_cid(fd, acid, manual_val);
        }
        self.set_cid(fd, param_to_cid(param), value)
    }

    fn set_auto(&self, param: CameraControlParam, auto_enabled: bool) -> Result<bool, String> {
        let Some(acid) = param_to_auto_cid(param) else {
            return Ok(false);
        };
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.device_path)
            .map_err(|e| e.to_string())?;
        let fd = file.as_raw_fd();
        let val = if param == CameraControlParam::Exposure {
            if auto_enabled { 3 } else { 1 }
        } else if auto_enabled {
            1
        } else {
            0
        };
        self.set_cid(fd, acid, val)?;
        Ok(auto_enabled)
    }
}

/// Simulated Facecam Pro (`0FD9:0079`) V4L2 control state for WSL & offline testing.
pub struct MockV4l2Backend {
    params: Mutex<HashMap<CameraControlParam, CameraControlBounds>>,
}

impl Default for MockV4l2Backend {
    fn default() -> Self {
        Self::new()
    }
}

impl MockV4l2Backend {
    pub fn new() -> Self {
        let mut m = HashMap::new();
        m.insert(
            CameraControlParam::Zoom,
            CameraControlBounds { value: 100, min: 100, max: 500, default_value: 100, is_auto: false },
        );
        m.insert(
            CameraControlParam::Pan,
            CameraControlBounds { value: 0, min: -36000, max: 36000, default_value: 0, is_auto: false },
        );
        m.insert(
            CameraControlParam::Tilt,
            CameraControlBounds { value: 0, min: -36000, max: 36000, default_value: 0, is_auto: false },
        );
        m.insert(
            CameraControlParam::Exposure,
            CameraControlBounds { value: 156, min: 1, max: 1250, default_value: 156, is_auto: true },
        );
        m.insert(
            CameraControlParam::Gain,
            CameraControlBounds { value: 32, min: 0, max: 100, default_value: 32, is_auto: false },
        );
        m.insert(
            CameraControlParam::WhiteBalanceKelvin,
            CameraControlBounds { value: 5200, min: 2800, max: 10000, default_value: 5200, is_auto: true },
        );
        m.insert(
            CameraControlParam::Focus,
            CameraControlBounds { value: 40, min: 0, max: 100, default_value: 40, is_auto: true },
        );
        m.insert(
            CameraControlParam::Brightness,
            CameraControlBounds { value: 50, min: 0, max: 100, default_value: 50, is_auto: false },
        );
        m.insert(
            CameraControlParam::Contrast,
            CameraControlBounds { value: 50, min: 0, max: 100, default_value: 50, is_auto: false },
        );
        m.insert(
            CameraControlParam::Saturation,
            CameraControlBounds { value: 50, min: 0, max: 100, default_value: 50, is_auto: false },
        );
        Self {
            params: Mutex::new(m),
        }
    }
}

impl V4l2Backend for MockV4l2Backend {
    fn is_physical(&self) -> bool {
        false
    }

    fn read_all(&self) -> HashMap<CameraControlParam, CameraControlBounds> {
        self.params.lock().map(|g| g.clone()).unwrap_or_default()
    }

    fn write_param(&self, param: CameraControlParam, value: i32) -> Result<i32, String> {
        let mut g = self.params.lock().map_err(|_| "lock poisoned".to_string())?;
        let entry = g
            .get_mut(&param)
            .ok_or_else(|| format!("unsupported param {param:?}"))?;
        entry.value = value.clamp(entry.min, entry.max);
        entry.is_auto = false;
        Ok(entry.value)
    }

    fn set_auto(&self, param: CameraControlParam, auto_enabled: bool) -> Result<bool, String> {
        let mut g = self.params.lock().map_err(|_| "lock poisoned".to_string())?;
        if let Some(entry) = g.get_mut(&param) {
            entry.is_auto = auto_enabled;
            if auto_enabled {
                entry.value = entry.default_value;
            }
            Ok(auto_enabled)
        } else {
            Ok(false)
        }
    }
}

pub struct CameraController {
    backend: Arc<dyn V4l2Backend>,
    cache: Mutex<HashMap<CameraControlParam, CameraControlBounds>>,
}

impl CameraController {
    pub fn auto_detect(device_path: &str) -> Self {
        let backend: Arc<dyn V4l2Backend> =
            if let Some(phys) = LinuxV4l2Backend::open_if_exists(device_path) {
                Arc::new(phys)
            } else {
                Arc::new(MockV4l2Backend::new())
            };
        let initial = backend.read_all();
        Self {
            backend,
            cache: Mutex::new(initial),
        }
    }

    pub fn with_backend(backend: Arc<dyn V4l2Backend>) -> Self {
        let initial = backend.read_all();
        Self {
            backend,
            cache: Mutex::new(initial),
        }
    }

    pub fn snapshot(&self) -> CameraRuntimeState {
        let mut values = HashMap::new();
        if let Ok(cache) = self.cache.lock() {
            for (k, v) in cache.iter() {
                values.insert(*k, (v.value, v.min, v.max, v.is_auto));
            }
        }
        CameraRuntimeState {
            connected: self.backend.is_physical(),
            values,
        }
    }

    pub fn adjust(&self, param: CameraControlParam, step: i32, ticks: i8, push_resets_auto: bool) -> Result<i32, String> {
        if step == 0 && push_resets_auto {
            return self.toggle_auto_or_reset(param);
        }
        let next = {
            let cache = self.cache.lock().map_err(|_| "lock poisoned".to_string())?;
            let bounds = cache
                .get(&param)
                .ok_or_else(|| format!("missing bounds for {param:?}"))?;
            (bounds.value + step * ticks as i32).clamp(bounds.min, bounds.max)
        };
        self.set_preset(param, next)
    }

    pub fn set_preset(&self, param: CameraControlParam, value: i32) -> Result<i32, String> {
        let written = self.backend.write_param(param, value)?;
        if let Ok(mut cache) = self.cache.lock() {
            if let Some(b) = cache.get_mut(&param) {
                b.value = written;
                b.is_auto = false;
            }
        }
        Ok(written)
    }

    pub fn toggle_auto_or_reset(&self, param: CameraControlParam) -> Result<i32, String> {
        let (has_auto, currently_auto, def_val) = {
            let cache = self.cache.lock().map_err(|_| "lock poisoned".to_string())?;
            let b = cache
                .get(&param)
                .ok_or_else(|| format!("missing bounds for {param:?}"))?;
            (param_to_auto_cid(param).is_some(), b.is_auto, b.default_value)
        };

        if has_auto {
            let next_auto = !currently_auto;
            let _ = self.backend.set_auto(param, next_auto)?;
            if let Ok(mut cache) = self.cache.lock() {
                if let Some(b) = cache.get_mut(&param) {
                    b.is_auto = next_auto;
                    if next_auto {
                        b.value = b.default_value;
                    }
                    return Ok(b.value);
                }
            }
            Ok(def_val)
        } else {
            self.set_preset(param, def_val)
        }
    }
}

fn all_params() -> &'static [CameraControlParam] {
    &[
        CameraControlParam::Zoom,
        CameraControlParam::Pan,
        CameraControlParam::Tilt,
        CameraControlParam::Exposure,
        CameraControlParam::Gain,
        CameraControlParam::WhiteBalanceKelvin,
        CameraControlParam::Focus,
        CameraControlParam::Brightness,
        CameraControlParam::Contrast,
        CameraControlParam::Saturation,
    ]
}

fn param_to_cid(p: CameraControlParam) -> u32 {
    match p {
        CameraControlParam::Zoom => V4L2_CID_ZOOM_ABSOLUTE,
        CameraControlParam::Pan => V4L2_CID_PAN_ABSOLUTE,
        CameraControlParam::Tilt => V4L2_CID_TILT_ABSOLUTE,
        CameraControlParam::Exposure => V4L2_CID_EXPOSURE_ABSOLUTE,
        CameraControlParam::Gain => V4L2_CID_GAIN,
        CameraControlParam::WhiteBalanceKelvin => V4L2_CID_WHITE_BALANCE_TEMPERATURE,
        CameraControlParam::Focus => V4L2_CID_FOCUS_ABSOLUTE,
        CameraControlParam::Brightness => V4L2_CID_BRIGHTNESS,
        CameraControlParam::Contrast => V4L2_CID_CONTRAST,
        CameraControlParam::Saturation => V4L2_CID_SATURATION,
    }
}

fn param_to_auto_cid(p: CameraControlParam) -> Option<u32> {
    match p {
        CameraControlParam::Exposure => Some(V4L2_CID_EXPOSURE_AUTO),
        CameraControlParam::WhiteBalanceKelvin => Some(V4L2_CID_AUTO_WHITE_BALANCE),
        CameraControlParam::Focus => Some(V4L2_CID_FOCUS_AUTO),
        _ => None,
    }
}
