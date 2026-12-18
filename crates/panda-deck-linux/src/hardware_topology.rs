use std::fs::{self, OpenOptions};
use std::path::Path;

use panda_deck_hid::{enumerate_elgato_hid_devices, DetectedHidDevice};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbNodeInfo {
    pub sysfs_name: String,
    pub vid: String,
    pub pid: String,
    pub product: String,
    pub manufacturer: String,
    pub serial: String,
    pub speed_mbps: String,
    pub is_elgato: bool,
    pub is_hub: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevicePermissionStatus {
    pub path: String,
    pub exists: bool,
    pub readable: bool,
    pub writable: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareDiagnosticsReport {
    pub elgato_hid_devices: Vec<DetectedHidDevice>,
    pub usb_devices: Vec<UsbNodeInfo>,
    pub permissions: Vec<DevicePermissionStatus>,
    pub udev_rule_hint: String,
}

/// Scans Linux `/sys/bus/usb/devices`, `/dev/hidraw*`, `/dev/uinput`, `/dev/video*`, and `hidapi`
/// to report Elgato Stream Deck + / Facecam Pro / USB Hub status & udev permissions.
pub fn scan_linux_hardware_topology() -> HardwareDiagnosticsReport {
    let elgato_hid_devices = enumerate_elgato_hid_devices().unwrap_or_default();
    let usb_devices = scan_sysfs_usb();
    let permissions = scan_device_permissions();

    HardwareDiagnosticsReport {
        elgato_hid_devices,
        usb_devices,
        permissions,
        udev_rule_hint: "Install packaging/udev/60-panda-deck.rules to /etc/udev/rules.d/ and run: sudo udevadm control --reload-rules && sudo udevadm trigger".to_string(),
    }
}

fn scan_sysfs_usb() -> Vec<UsbNodeInfo> {
    let mut out = Vec::new();
    let root = Path::new("/sys/bus/usb/devices");
    let Ok(entries) = fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let vid = read_trim(&p.join("idVendor"));
        let pid = read_trim(&p.join("idProduct"));
        if vid.is_empty() || pid.is_empty() {
            continue;
        }
        let dev_class = read_trim(&p.join("bDeviceClass"));
        let product = read_trim(&p.join("product"));
        let manufacturer = read_trim(&p.join("manufacturer"));
        let serial = read_trim(&p.join("serial"));
        let speed_mbps = read_trim(&p.join("speed"));
        let is_elgato = vid.eq_ignore_ascii_case("0fd9");
        let is_hub = dev_class == "09" || product.to_ascii_lowercase().contains("hub");

        out.push(UsbNodeInfo {
            sysfs_name: entry.file_name().to_string_lossy().to_string(),
            vid,
            pid,
            product,
            manufacturer,
            serial,
            speed_mbps,
            is_elgato,
            is_hub,
        });
    }
    out.sort_by(|a, b| b.is_elgato.cmp(&a.is_elgato).then(a.sysfs_name.cmp(&b.sysfs_name)));
    out
}

fn scan_device_permissions() -> Vec<DevicePermissionStatus> {
    let mut list = Vec::new();

    // Check /dev/uinput
    list.push(check_dev_node("/dev/uinput", "Linux virtual keyboard/hotkey injection"));

    // Check /dev/hidraw*
    if let Ok(entries) = fs::read_dir("/dev") {
        let mut hidraws: Vec<String> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("hidraw") || name.starts_with("video") {
                    Some(format!("/dev/{name}"))
                } else {
                    None
                }
            })
            .collect();
        hidraws.sort();
        for path in hidraws {
            let note = if path.contains("hidraw") {
                "USB HID raw device"
            } else {
                "V4L2 video device"
            };
            list.push(check_dev_node(&path, note));
        }
    }

    list
}

fn check_dev_node(path: &str, note: &str) -> DevicePermissionStatus {
    let exists = Path::new(path).exists();
    let readable = exists && OpenOptions::new().read(true).open(path).is_ok();
    let writable = exists && OpenOptions::new().write(true).open(path).is_ok();
    DevicePermissionStatus {
        path: path.to_string(),
        exists,
        readable,
        writable,
        note: note.to_string(),
    }
}

fn read_trim(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}
