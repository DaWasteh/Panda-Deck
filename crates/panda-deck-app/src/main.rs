use std::collections::VecDeque;
use std::path::Path;

use panda_deck_app::app::{load_ui_script, PandaDeckEframeApp};
use panda_deck_app::runtime::{run_daemon_loop, HardwareConnectionMode};
use panda_deck_app::theme::install_panda_fonts;
use panda_deck_core::{import_sd_profile, load_or_init_config, resolve_config_dir, save_config};
use panda_deck_linux::{scan_linux_hardware_topology, MprisController, PulseMixer};

const UDEV_RULES_TEXT: &str = r#"# Elgato Stream Deck & peripherals (VID 0x0FD9) + Linux uinput virtual hotkeys
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0fd9", MODE="0660", TAG+="uaccess"
SUBSYSTEM=="usb", ATTRS{idVendor}=="0fd9", MODE="0660", TAG+="uaccess"
KERNEL=="uinput", SUBSYSTEM=="misc", MODE="0660", TAG+="uaccess", OPTIONS+="static_node=uinput"
"#;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if let Some(first) = args.first().map(|s| s.as_str()) {
        match first {
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--version" | "-V" => {
                println!("panda-deck {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "udev-rules" => {
                print!("{UDEV_RULES_TEXT}");
                return;
            }
            "devices" => {
                run_devices_command();
                return;
            }
            "import-profile" => {
                let Some(path_str) = args.get(1) else {
                    eprintln!("Usage: panda-deck import-profile <path/to/Profile.sdProfile>");
                    std::process::exit(2);
                };
                run_import_command(Path::new(path_str));
                return;
            }
            "--daemon" => {
                let mode = parse_mode(&args);
                run_daemon_loop(mode);
                return;
            }
            _ => {}
        }
    }

    let mode = parse_mode(&args);
    let mut script = VecDeque::new();
    if let Some(idx) = args.iter().position(|a| a == "--ui-script") {
        if let Some(path) = args.get(idx + 1) {
            script = load_ui_script(Path::new(path));
        }
    } else if let Ok(env_script) = std::env::var("PANDA_DECK_UI_SCRIPT") {
        if !env_script.trim().is_empty() {
            script = load_ui_script(Path::new(&env_script));
        }
    }

    let native_options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1380.0, 860.0])
            .with_min_inner_size([1060.0, 680.0])
            .with_title("Panda Deck — Elgato Stream Deck + Linux Workbench"),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        "Panda Deck",
        native_options,
        Box::new(move |cc| {
            install_panda_fonts(&cc.egui_ctx);
            Ok(Box::new(PandaDeckEframeApp::new(mode, script)))
        }),
    ) {
        eprintln!("Failed to launch Panda Deck GUI: {err}");
        std::process::exit(1);
    }
}

fn parse_mode(args: &[String]) -> HardwareConnectionMode {
    if args.iter().any(|a| a == "--virtual") {
        HardwareConnectionMode::ForceVirtual
    } else if args.iter().any(|a| a == "--usb") {
        HardwareConnectionMode::PhysicalUsbOnly
    } else {
        HardwareConnectionMode::AutoOrVirtual
    }
}

fn run_devices_command() {
    let report = scan_linux_hardware_topology();
    println!("=== Panda Deck Hardware & Linux Diagnostics ===");
    println!("Elgato HID devices ({}):", report.elgato_hid_devices.len());
    for d in &report.elgato_hid_devices {
        println!(
            "  - {} (0x{:04X}:0x{:04X}, SN: {}) -> {}",
            d.product_name, d.vid, d.pid, d.serial_number, d.path
        );
    }
    println!("\nDevice Node Permissions:");
    for p in &report.permissions {
        println!(
            "  - {} [exists={}, r={}, w={}] ({})",
            p.path, p.exists, p.readable, p.writable, p.note
        );
    }
    println!("\nUSB Sysfs Nodes (Elgato & Hubs):");
    for u in report.usb_devices.iter().filter(|u| u.is_elgato || u.is_hub) {
        println!(
            "  - {}:{} {} ({} Mbps)",
            u.vid, u.pid, u.product, u.speed_mbps
        );
    }

    let mixer = PulseMixer::new();
    let ps = mixer.refresh_blocking();
    println!(
        "\nPulseAudio: connected={} server='{}' sinks={} sources={} sink_inputs={}",
        ps.connected,
        ps.server_info,
        ps.sinks.len(),
        ps.sources.len(),
        ps.sink_inputs.len()
    );
    let mpris = MprisController::new("spotify");
    println!("MPRIS2 Players: {:?}", mpris.list_players());
}

fn run_import_command(sd_path: &Path) {
    let cfg_dir = resolve_config_dir();
    let mut cfg = load_or_init_config(&cfg_dir).unwrap_or_else(|e| {
        eprintln!("Failed to load config: {e}");
        std::process::exit(1);
    });
    let assets_dir = cfg_dir.join("assets");
    match import_sd_profile(sd_path, &assets_dir) {
        Ok(profile) => {
            println!(
                "Imported '{}' ({} root pages, {} folders)",
                profile.name,
                profile.root_pages.len(),
                profile.folders.len()
            );
            let id = profile.id;
            cfg.profiles.push(profile);
            cfg.active_profile_id = id;
            if let Err(e) = save_config(&cfg_dir, &cfg) {
                eprintln!("Failed to save config: {e}");
                std::process::exit(1);
            }
            println!("Saved to {}", cfg_dir.display());
        }
        Err(e) => {
            eprintln!("Import failed: {e}");
            std::process::exit(1);
        }
    }
}

fn print_help() {
    println!(
        "Panda Deck v{}\n\n\
USAGE:\n\
  panda-deck                  Launch GUI workbench\n\
  panda-deck --virtual        Launch GUI using Virtual Stream Deck + Simulator\n\
  panda-deck --usb            Require physical Stream Deck + (0FD9:0084)\n\
  panda-deck --daemon         Run headless hardware service\n\
  panda-deck devices          Scan HID, USB hubs, PulseAudio, MPRIS2, and udev permissions\n\
  panda-deck import-profile <dir.sdProfile>  Import an Elgato ProfilesV3 profile\n\
  panda-deck udev-rules       Print Ubuntu udev rules\n\
  panda-deck --version        Print version information\n",
        env!("CARGO_PKG_VERSION")
    );
}
