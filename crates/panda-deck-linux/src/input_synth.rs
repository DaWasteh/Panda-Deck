use std::ffi::{CStr, CString};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use panda_deck_core::MediaAction;

// Linux input event & uinput constants
const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const SYN_REPORT: u16 = 0;

// ioctl numbers on x86_64/aarch64 Linux for /dev/uinput
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;

const BUS_USB: u16 = 0x03;

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct InputEvent {
    tv_sec: libc::time_t,
    tv_usec: libc::suseconds_t,
    type_: u16,
    code: u16,
    value: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBackendKind {
    Uinput,
    XTest,
    SimulatedLog,
}

/// Synthesizes Linux keyboard hotkeys, text snippets, and multimedia keys via `/dev/uinput`,
/// falling back cleanly to `libXtst.so.6` on X11 or an observable test log in unprivileged sandboxes.
pub struct InputSynthesizer {
    uinput_file: Option<File>,
    backend: InputBackendKind,
    emitted_log: Arc<Mutex<Vec<String>>>,
}

impl Default for InputSynthesizer {
    fn default() -> Self {
        Self::new()
    }
}

impl InputSynthesizer {
    pub fn new() -> Self {
        match Self::try_open_uinput() {
            Some(file) => Self {
                uinput_file: Some(file),
                backend: InputBackendKind::Uinput,
                emitted_log: Arc::new(Mutex::new(Vec::new())),
            },
            None => {
                let backend = if has_x11_xtest() {
                    InputBackendKind::XTest
                } else {
                    InputBackendKind::SimulatedLog
                };
                Self {
                    uinput_file: None,
                    backend,
                    emitted_log: Arc::new(Mutex::new(Vec::new())),
                }
            }
        }
    }

    pub fn backend_kind(&self) -> InputBackendKind {
        self.backend
    }

    pub fn recent_emitted(&self) -> Vec<String> {
        self.emitted_log
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn send_hotkey(&mut self, keys: &[String]) -> Result<(), String> {
        if keys.is_empty() {
            return Ok(());
        }
        let codes: Vec<u16> = keys.iter().filter_map(|k| map_key_name(k)).collect();
        if codes.is_empty() {
            return Err(format!("no recognized keycodes in {:?}", keys));
        }

        self.record(format!("HOTKEY:{}", keys.join("+")));

        if self.uinput_file.is_some() {
            for &code in &codes {
                self.uinput_emit(code, 1)?;
            }
            thread::sleep(Duration::from_millis(12));
            for &code in codes.iter().rev() {
                self.uinput_emit(code, 0)?;
            }
        } else if self.backend == InputBackendKind::XTest {
            x11_send_hotkey(keys);
        }
        Ok(())
    }

    pub fn send_text(&mut self, text: &str, send_enter: bool) -> Result<(), String> {
        self.record(format!("TEXT:{text}"));
        if self.uinput_file.is_some() {
            for ch in text.chars() {
                if let Some((shift, code)) = map_ascii_char(ch) {
                    if shift {
                        self.uinput_emit(KEY_LEFTSHIFT, 1)?;
                    }
                    self.uinput_emit(code, 1)?;
                    self.uinput_emit(code, 0)?;
                    if shift {
                        self.uinput_emit(KEY_LEFTSHIFT, 0)?;
                    }
                }
            }
            if send_enter {
                self.uinput_emit(KEY_ENTER, 1)?;
                self.uinput_emit(KEY_ENTER, 0)?;
            }
        } else if self.backend == InputBackendKind::XTest {
            for ch in text.chars() {
                if let Some((shift, _)) = map_ascii_char(ch) {
                    let s = ch.to_string();
                    if shift {
                        x11_send_hotkey(&["Shift".to_string(), s]);
                    } else {
                        x11_send_hotkey(&[s]);
                    }
                }
            }
            if send_enter {
                x11_send_hotkey(&["Return".to_string()]);
            }
        }
        Ok(())
    }

    pub fn send_media(&mut self, action: MediaAction) -> Result<(), String> {
        let key_name = match action {
            MediaAction::PlayPause => "PlayPause",
            MediaAction::NextTrack => "NextTrack",
            MediaAction::PrevTrack => "PrevTrack",
            MediaAction::VolumeStep(d) if d >= 0 => "VolumeUp",
            MediaAction::VolumeStep(_) => "VolumeDown",
            MediaAction::ShuffleToggle | MediaAction::RepeatCycle => "PlayPause",
        };
        self.send_hotkey(&[key_name.to_string()])
    }

    fn record(&self, entry: String) {
        if let Ok(mut g) = self.emitted_log.lock() {
            if g.len() >= 100 {
                g.remove(0);
            }
            g.push(entry);
        }
    }

    fn try_open_uinput() -> Option<File> {
        let file = OpenOptions::new().write(true).open("/dev/uinput").ok()?;
        let fd = file.as_raw_fd();
        unsafe {
            if libc::ioctl(fd, UI_SET_EVBIT, EV_KEY as libc::c_int) < 0 {
                return None;
            }
            if libc::ioctl(fd, UI_SET_EVBIT, EV_SYN as libc::c_int) < 0 {
                return None;
            }
            for code in 1..=248u16 {
                let _ = libc::ioctl(fd, UI_SET_KEYBIT, code as libc::c_int);
            }
            let mut setup = UinputSetup {
                id: InputId {
                    bustype: BUS_USB,
                    vendor: 0x0FD9,
                    product: 0x0084,
                    version: 1,
                },
                name: [0; 80],
                ff_effects_max: 0,
            };
            let label = b"Panda Deck Virtual Keyboard";
            setup.name[..label.len()].copy_from_slice(label);
            if libc::ioctl(fd, UI_DEV_SETUP, &setup) < 0 {
                return None;
            }
            if libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                return None;
            }
        }
        thread::sleep(Duration::from_millis(50));
        Some(file)
    }

    fn uinput_emit(&mut self, code: u16, value: i32) -> Result<(), String> {
        let Some(ref mut file) = self.uinput_file else {
            return Ok(());
        };
        let ev = InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_: EV_KEY,
            code,
            value,
        };
        let syn = InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_: EV_SYN,
            code: SYN_REPORT,
            value: 0,
        };
        write_struct(file, &ev).map_err(|e| e.to_string())?;
        write_struct(file, &syn).map_err(|e| e.to_string())?;
        Ok(())
    }
}

impl Drop for InputSynthesizer {
    fn drop(&mut self) {
        if let Some(ref file) = self.uinput_file {
            unsafe {
                let _ = libc::ioctl(file.as_raw_fd(), UI_DEV_DESTROY);
            }
        }
    }
}

fn write_struct<T>(file: &mut File, val: &T) -> std::io::Result<()> {
    let slice = unsafe {
        std::slice::from_raw_parts((val as *const T) as *const u8, std::mem::size_of::<T>())
    };
    file.write_all(slice)
}

/// Reads the active X11 window `WM_CLASS` using `dlopen("libX11.so.6")` for Smart Profiles.
pub fn query_active_x11_window_class() -> Option<String> {
    std::env::var_os("DISPLAY")?;
    unsafe {
        let lib_name = CString::new("libX11.so.6").ok()?;
        let handle = libc::dlopen(lib_name.as_ptr(), libc::RTLD_LAZY);
        if handle.is_null() {
            return None;
        }
        type XOpenDisplayFn = unsafe extern "C" fn(*const libc::c_char) -> *mut libc::c_void;
        type XCloseDisplayFn = unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int;
        type XDefaultRootWindowFn = unsafe extern "C" fn(*mut libc::c_void) -> libc::c_ulong;
        type XInternAtomFn = unsafe extern "C" fn(*mut libc::c_void, *const libc::c_char, libc::c_int) -> libc::c_ulong;
        type XGetWindowPropertyFn = unsafe extern "C" fn(
            *mut libc::c_void,
            libc::c_ulong,
            libc::c_ulong,
            libc::c_long,
            libc::c_long,
            libc::c_int,
            libc::c_ulong,
            *mut libc::c_ulong,
            *mut libc::c_int,
            *mut libc::c_ulong,
            *mut libc::c_ulong,
            *mut *mut libc::c_uchar,
        ) -> libc::c_int;
        type XFreeFn = unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int;

        let x_open: XOpenDisplayFn = std::mem::transmute(libc::dlsym(handle, c"XOpenDisplay".as_ptr()));
        let x_close: XCloseDisplayFn = std::mem::transmute(libc::dlsym(handle, c"XCloseDisplay".as_ptr()));
        let x_root: XDefaultRootWindowFn = std::mem::transmute(libc::dlsym(handle, c"XDefaultRootWindow".as_ptr()));
        let x_atom: XInternAtomFn = std::mem::transmute(libc::dlsym(handle, c"XInternAtom".as_ptr()));
        let x_prop: XGetWindowPropertyFn = std::mem::transmute(libc::dlsym(handle, c"XGetWindowProperty".as_ptr()));
        let x_free: XFreeFn = std::mem::transmute(libc::dlsym(handle, c"XFree".as_ptr()));

        let dpy = x_open(std::ptr::null());
        if dpy.is_null() {
            libc::dlclose(handle);
            return None;
        }
        let root = x_root(dpy);
        let net_active = x_atom(dpy, c"_NET_ACTIVE_WINDOW".as_ptr(), 1);
        let wm_class_atom = x_atom(dpy, c"WM_CLASS".as_ptr(), 1);

        let mut actual_type: libc::c_ulong = 0;
        let mut actual_fmt: libc::c_int = 0;
        let mut nitems: libc::c_ulong = 0;
        let mut bytes_after: libc::c_ulong = 0;
        let mut prop_ptr: *mut libc::c_uchar = std::ptr::null_mut();

        let mut result = None;
        if net_active != 0
            && x_prop(
                dpy,
                root,
                net_active,
                0,
                1,
                0,
                33, // XA_WINDOW
                &mut actual_type,
                &mut actual_fmt,
                &mut nitems,
                &mut bytes_after,
                &mut prop_ptr,
            ) == 0
            && !prop_ptr.is_null()
            && nitems >= 1
        {
            let active_win = *(prop_ptr as *const libc::c_ulong);
            x_free(prop_ptr as *mut libc::c_void);
            if active_win != 0 && wm_class_atom != 0 {
                let mut cls_ptr: *mut libc::c_uchar = std::ptr::null_mut();
                if x_prop(
                    dpy,
                    active_win,
                    wm_class_atom,
                    0,
                    64,
                    0,
                    31, // XA_STRING
                    &mut actual_type,
                    &mut actual_fmt,
                    &mut nitems,
                    &mut bytes_after,
                    &mut cls_ptr,
                ) == 0
                    && !cls_ptr.is_null()
                {
                    let bytes = std::slice::from_raw_parts(cls_ptr, nitems as usize);
                    let text = bytes
                        .split(|&b| b == 0)
                        .rfind(|s| !s.is_empty())
                        .map(|s| String::from_utf8_lossy(s).to_string())
                        .unwrap_or_default();
                    if !text.is_empty() {
                        result = Some(text);
                    }
                    x_free(cls_ptr as *mut libc::c_void);
                }
            }
        }
        x_close(dpy);
        libc::dlclose(handle);
        result
    }
}

fn has_x11_xtest() -> bool {
    if std::env::var_os("DISPLAY").is_none() {
        return false;
    }
    unsafe {
        let h = libc::dlopen(c"libXtst.so.6".as_ptr(), libc::RTLD_LAZY);
        if h.is_null() {
            return false;
        }
        let ok = !libc::dlsym(h, c"XTestFakeKeyEvent".as_ptr()).is_null();
        libc::dlclose(h);
        ok
    }
}

fn x11_send_hotkey(keys: &[String]) {
    unsafe {
        let h_x11 = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY);
        let h_xtst = libc::dlopen(c"libXtst.so.6".as_ptr(), libc::RTLD_LAZY);
        if h_x11.is_null() || h_xtst.is_null() {
            if !h_x11.is_null() {
                libc::dlclose(h_x11);
            }
            if !h_xtst.is_null() {
                libc::dlclose(h_xtst);
            }
            return;
        }

        type XOpenDisplayFn = unsafe extern "C" fn(*const libc::c_char) -> *mut libc::c_void;
        type XCloseDisplayFn = unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int;
        type XFlushFn = unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int;
        type XStringToKeysymFn = unsafe extern "C" fn(*const libc::c_char) -> libc::c_ulong;
        type XKeysymToKeycodeFn = unsafe extern "C" fn(*mut libc::c_void, libc::c_ulong) -> u32;
        type XTestFakeKeyEventFn =
            unsafe extern "C" fn(*mut libc::c_void, u32, libc::c_int, libc::c_ulong) -> libc::c_int;

        let x_open: XOpenDisplayFn = std::mem::transmute(libc::dlsym(h_x11, c"XOpenDisplay".as_ptr()));
        let x_close: XCloseDisplayFn = std::mem::transmute(libc::dlsym(h_x11, c"XCloseDisplay".as_ptr()));
        let x_flush: XFlushFn = std::mem::transmute(libc::dlsym(h_x11, c"XFlush".as_ptr()));
        let x_str_sym: XStringToKeysymFn = std::mem::transmute(libc::dlsym(h_x11, c"XStringToKeysym".as_ptr()));
        let x_sym_code: XKeysymToKeycodeFn = std::mem::transmute(libc::dlsym(h_x11, c"XKeysymToKeycode".as_ptr()));
        let x_fake: XTestFakeKeyEventFn = std::mem::transmute(libc::dlsym(h_xtst, c"XTestFakeKeyEvent".as_ptr()));

        let dpy = x_open(std::ptr::null());
        if !dpy.is_null() {
            let mut keycodes = Vec::new();
            for k in keys {
                let sym_name = match k.to_ascii_lowercase().as_str() {
                    "ctrl" | "control" => "Control_L",
                    "shift" => "Shift_L",
                    "alt" => "Alt_L",
                    "super" | "meta" => "Super_L",
                    "enter" | "return" => "Return",
                    "space" => "space",
                    "tab" => "Tab",
                    "esc" | "escape" => "Escape",
                    "playpause" => "XF86AudioPlay",
                    "nexttrack" => "XF86AudioNext",
                    "prevtrack" => "XF86AudioPrev",
                    "volumeup" => "XF86AudioRaiseVolume",
                    "volumedown" => "XF86AudioLowerVolume",
                    "mute" => "XF86AudioMute",
                    _ => k.as_str(),
                };
                if let Ok(c_sym) = CString::new(sym_name) {
                    let sym = x_str_sym(c_sym.as_ptr());
                    if sym != 0 {
                        let kc = x_sym_code(dpy, sym);
                        if kc != 0 {
                            keycodes.push(kc);
                        }
                    }
                }
            }
            for &kc in &keycodes {
                x_fake(dpy, kc, 1, 0);
            }
            for &kc in keycodes.iter().rev() {
                x_fake(dpy, kc, 0, 0);
            }
            x_flush(dpy);
            x_close(dpy);
        }

        libc::dlclose(h_xtst);
        libc::dlclose(h_x11);
    }
}

pub fn _cstr_safe(s: &CStr) -> String {
    s.to_string_lossy().to_string()
}

// Standard Linux input-event-codes.h keycodes
const KEY_ESC: u16 = 1;
const KEY_1: u16 = 2;
const KEY_MINUS: u16 = 12;
const KEY_EQUAL: u16 = 13;
const KEY_BACKSPACE: u16 = 14;
const KEY_TAB: u16 = 15;
const KEY_Q: u16 = 16;
const KEY_W: u16 = 17;
const KEY_E: u16 = 18;
const KEY_R: u16 = 19;
const KEY_T: u16 = 20;
const KEY_Y: u16 = 21;
const KEY_U: u16 = 22;
const KEY_I: u16 = 23;
const KEY_O: u16 = 24;
const KEY_P: u16 = 25;
const KEY_ENTER: u16 = 28;
const KEY_LEFTCTRL: u16 = 29;
const KEY_A: u16 = 30;
const KEY_S: u16 = 31;
const KEY_D: u16 = 32;
const KEY_F: u16 = 33;
const KEY_G: u16 = 34;
const KEY_H: u16 = 35;
const KEY_J: u16 = 36;
const KEY_K: u16 = 37;
const KEY_L: u16 = 38;
const KEY_SEMICOLON: u16 = 39;
const KEY_APOSTROPHE: u16 = 40;
const KEY_LEFTSHIFT: u16 = 42;
const KEY_Z: u16 = 44;
const KEY_X: u16 = 45;
const KEY_C: u16 = 46;
const KEY_V: u16 = 47;
const KEY_B: u16 = 48;
const KEY_N: u16 = 49;
const KEY_M: u16 = 50;
const KEY_COMMA: u16 = 51;
const KEY_DOT: u16 = 52;
const KEY_SLASH: u16 = 53;
const KEY_LEFTALT: u16 = 56;
const KEY_SPACE: u16 = 57;
const KEY_F1: u16 = 59;
const KEY_F11: u16 = 87;
const KEY_F12: u16 = 88;
const KEY_UP: u16 = 103;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_DOWN: u16 = 108;
const KEY_DELETE: u16 = 111;
const KEY_MUTE: u16 = 113;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_LEFTMETA: u16 = 125;
const KEY_NEXTSONG: u16 = 163;
const KEY_PLAYPAUSE: u16 = 164;
const KEY_PREVIOUSSONG: u16 = 165;
const KEY_F13: u16 = 183;

pub fn map_key_name(name: &str) -> Option<u16> {
    match name.trim().to_ascii_lowercase().as_str() {
        "ctrl" | "control" | "lctrl" => Some(KEY_LEFTCTRL),
        "shift" | "lshift" => Some(KEY_LEFTSHIFT),
        "alt" | "lalt" => Some(KEY_LEFTALT),
        "super" | "meta" | "win" => Some(KEY_LEFTMETA),
        "enter" | "return" => Some(KEY_ENTER),
        "space" => Some(KEY_SPACE),
        "tab" => Some(KEY_TAB),
        "esc" | "escape" => Some(KEY_ESC),
        "backspace" => Some(KEY_BACKSPACE),
        "delete" | "del" => Some(KEY_DELETE),
        "up" => Some(KEY_UP),
        "down" => Some(KEY_DOWN),
        "left" => Some(KEY_LEFT),
        "right" => Some(KEY_RIGHT),
        "mute" => Some(KEY_MUTE),
        "volumedown" => Some(KEY_VOLUMEDOWN),
        "volumeup" => Some(KEY_VOLUMEUP),
        "playpause" => Some(KEY_PLAYPAUSE),
        "nexttrack" => Some(KEY_NEXTSONG),
        "prevtrack" => Some(KEY_PREVIOUSSONG),
        s if s.starts_with('f') && s.len() >= 2 => {
            let num: u16 = s[1..].parse().ok()?;
            match num {
                1..=10 => Some(KEY_F1 + num - 1),
                11 => Some(KEY_F11),
                12 => Some(KEY_F12),
                13..=24 => Some(KEY_F13 + (num - 13)),
                _ => None,
            }
        }
        s if s.len() == 1 => map_ascii_char(s.chars().next()?).map(|(_, c)| c),
        _ => None,
    }
}

fn map_ascii_char(ch: char) -> Option<(bool, u16)> {
    let shift = ch.is_ascii_uppercase();
    let code = match ch.to_ascii_lowercase() {
        'a' => KEY_A,
        'b' => KEY_B,
        'c' => KEY_C,
        'd' => KEY_D,
        'e' => KEY_E,
        'f' => KEY_F,
        'g' => KEY_G,
        'h' => KEY_H,
        'i' => KEY_I,
        'j' => KEY_J,
        'k' => KEY_K,
        'l' => KEY_L,
        'm' => KEY_M,
        'n' => KEY_N,
        'o' => KEY_O,
        'p' => KEY_P,
        'q' => KEY_Q,
        'r' => KEY_R,
        's' => KEY_S,
        't' => KEY_T,
        'u' => KEY_U,
        'v' => KEY_V,
        'w' => KEY_W,
        'x' => KEY_X,
        'y' => KEY_Y,
        'z' => KEY_Z,
        '1' => KEY_1,
        '2' => 3,
        '3' => 4,
        '4' => 5,
        '5' => 6,
        '6' => 7,
        '7' => 8,
        '8' => 9,
        '9' => 10,
        '0' => 11,
        ' ' => KEY_SPACE,
        '-' => KEY_MINUS,
        '=' => KEY_EQUAL,
        ';' => KEY_SEMICOLON,
        '\'' => KEY_APOSTROPHE,
        ',' => KEY_COMMA,
        '.' => KEY_DOT,
        '/' => KEY_SLASH,
        '!' => return Some((true, KEY_1)),
        '@' => return Some((true, 3)),
        '#' => return Some((true, 4)),
        '$' => return Some((true, 5)),
        '%' => return Some((true, 6)),
        ':' => return Some((true, KEY_SEMICOLON)),
        '?' => return Some((true, KEY_SLASH)),
        _ => return None,
    };
    Some((shift, code))
}
