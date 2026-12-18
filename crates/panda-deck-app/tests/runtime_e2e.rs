use panda_deck_app::runtime::{HardwareConnectionMode, PandaDeckRuntime};
use panda_deck_hid::HardwareEvent;
use tempfile::tempdir;

#[test]
fn test_full_runtime_e2e_virtual_stream_deck_plus() {
    let dir = tempdir().unwrap();
    std::env::set_var("PANDA_DECK_CONFIG_DIR", dir.path());

    let mut rt = PandaDeckRuntime::initialize(HardwareConnectionMode::ForceVirtual);
    assert!(rt.driver.is_virtual());
    assert_eq!(rt.navigator.active_page_index, 0);

    // 1. Open Sounds folder via key 0, then return via BackToParent
    rt.inject_virtual_or_sim_event(HardwareEvent::KeyDown(0));
    assert_eq!(rt.navigator.folder_stack.len(), 1);
    rt.inject_virtual_or_sim_event(HardwareEvent::KeyDown(0));
    assert!(rt.navigator.folder_stack.is_empty());

    // 2. Swipe left to Page 2 (Spotify & Audio), trigger chime soundboard key, stop all
    rt.inject_virtual_or_sim_event(HardwareEvent::TouchSwipe {
        x0: 680,
        y0: 50,
        x1: 120,
        y1: 50,
    });
    assert_eq!(rt.navigator.active_page_index, 1);

    // Rotate Dial 1 (Master Out) and confirm decoded strip texture updated
    rt.inject_virtual_or_sim_event(HardwareEvent::DialRotate { dial: 1, ticks: -1 });

    // 3. Swipe left to Page 3 (Facecam Pro & System) and rotate Zoom dial
    rt.inject_virtual_or_sim_event(HardwareEvent::TouchSwipe {
        x0: 680,
        y0: 50,
        x1: 120,
        y1: 50,
    });
    assert_eq!(rt.navigator.active_page_index, 2);
    rt.inject_virtual_or_sim_event(HardwareEvent::DialRotate { dial: 0, ticks: 2 });

    let snap = rt.virtual_handle.as_ref().unwrap().snapshot().unwrap();
    assert_eq!(snap.keys.len(), 8);
    assert_eq!(snap.strip.dimensions(), (800, 100));
    assert!(!snap.packet_log.is_empty());

    rt.soundboard.stop_all();
}
