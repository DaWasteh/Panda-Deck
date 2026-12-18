use std::process::Command;

use crate::input_synth::InputSynthesizer;

pub fn open_url_in_browser(url: &str) -> Result<(), String> {
    if url.trim().is_empty() {
        return Err("empty URL".to_string());
    }
    for bin in ["xdg-open", "gio", "firefox", "google-chrome", "chromium", "wslview"] {
        if let Ok(mut child) = Command::new(bin).arg(url).spawn() {
            // Do not wait indefinitely; reap asynchronously if fast
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
    }
    Err(format!("no browser opener found for {url}"))
}

pub fn launch_app(command: &str, args: &[String]) -> Result<(), String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("empty command".to_string());
    }
    let mut child = if args.is_empty() && trimmed.contains(' ') {
        let mut cmd = Command::new("sh");
        cmd.arg("-lc").arg(trimmed);
        cmd.spawn().map_err(|e| format!("failed to launch '{trimmed}': {e}"))?
    } else {
        Command::new(trimmed)
            .args(args)
            .spawn()
            .map_err(|e| format!("failed to launch '{trimmed}': {e}"))?
    };
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn close_active_window(synth: &mut InputSynthesizer) -> Result<(), String> {
    synth.send_hotkey(&["Alt".to_string(), "F4".to_string()])
}
