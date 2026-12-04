//! The default numpad bindings, and proof that each one parses and registers
//! as a Windows global hotkey. The in-game menu offers the same list of keys,
//! so a binding that parses here parses there.

/// Recovery shortcuts usable on keyboards without a numeric keypad.
pub const SETTINGS_FALLBACK: &str = "Ctrl+Alt+F10";
pub const BOARD_FALLBACK: &str = "Ctrl+Alt+F9";

/// (config field, default binding) - must match `HotkeyConfig::default()`.
#[cfg(test)]
pub const DEFAULTS: &[(&str, &str)] = &[
    ("menu", "NumpadMultiply"),
    ("hold_board", "NumpadAdd"),
    ("toggle", "NumpadDecimal"),
    ("edit_mode", "Numpad0"),
    ("help", "Numpad1"),
    ("group", "Numpad2"),
    ("retreat", "Numpad3"),
    ("careful", "Numpad4"),
    ("on_my_way", "Numpad5"),
    ("roshan", "Numpad6"),
    ("matchup", "Numpad7"),
];

#[cfg(test)]
mod tests {
    use super::{BOARD_FALLBACK, DEFAULTS, SETTINGS_FALLBACK};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use std::{
        sync::Mutex,
        thread,
        time::Duration,
    };

    static REGISTRATION: Mutex<()> = Mutex::new(());

    /// The defaults in this file must stay in sync with the config defaults.
    #[test]
    fn defaults_match_config() {
        let d = crate::config::HotkeyConfig::default();
        let got: &[(&str, &str)] = &[
            ("menu", d.menu.as_str()),
            ("hold_board", d.hold_board.as_str()),
            ("toggle", d.toggle.as_str()),
            ("edit_mode", d.edit_mode.as_str()),
            ("help", d.help.as_str()),
            ("group", d.group.as_str()),
            ("retreat", d.retreat.as_str()),
            ("careful", d.careful.as_str()),
            ("on_my_way", d.on_my_way.as_str()),
            ("roshan", d.roshan.as_str()),
            ("matchup", d.matchup.as_str()),
        ];
        assert_eq!(got, DEFAULTS);
    }

    /// Every default key name must parse - the overlay registers exactly these
    /// strings, and a name that fails to parse is a dead hotkey.
    #[test]
    fn every_default_parses() {
        for (_field, spec) in DEFAULTS {
            let _hk: global_hotkey::hotkey::HotKey = spec
                .parse()
                .unwrap_or_else(|e| panic!("{spec} does not parse: {e}"));
        }
    }

    /// Registers all defaults on one manager, the way the overlay does,
    /// then unregisters them. Fails if any binding is taken or invalid.
    ///
    /// Runs on a dedicated thread with a message loop, like the overlay's UI
    /// thread, and only once per test binary: a global hotkey is bound to the
    /// thread that registered it, so it cannot be registered from one test and
    /// unregistered from another.
    #[test]
    fn every_default_registers_globally() {
        let _guard = REGISTRATION.lock().unwrap();
        let t = thread::spawn(move || {
            let mgr = GlobalHotKeyManager::new().expect("hotkey manager");
            for (field, spec) in DEFAULTS.iter().copied().chain([
                ("settings recovery", SETTINGS_FALLBACK),
                ("board recovery", BOARD_FALLBACK),
            ]) {
                let hk: global_hotkey::hotkey::HotKey = spec.parse().expect("parses");
                match mgr.register(hk) {
                    Ok(()) => {
                        let _ = mgr.unregister(hk);
                    }
                    Err(e) => panic!("RegisterHotKey failed for {spec} ({field}): {e}"),
                }
            }
        });
        t.join().expect("registration thread panicked");
    }

    /// The overlay's event path: a registered key press must arrive on the
    /// global channel. Posts WM_HOTKEY to the manager's hidden window - the
    /// same message Windows delivers when the key is pressed - and waits for
    /// the event to come back.
    ///
    /// The manager and the message pump live on one dedicated thread, exactly
    /// like the overlay's UI thread; the test thread only polls the channel.
    #[test]
    fn a_press_reaches_the_event_channel() {
        let _guard = REGISTRATION.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let worker = thread::spawn(move || {
            // The hidden window the manager creates; find it by class.
            use windows_sys::Win32::{
                System::Threading::GetCurrentThreadId,
                UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, SendMessageW, WM_HOTKEY},
            };
            let mgr = GlobalHotKeyManager::new().expect("hotkey manager");
            let binds = [(DEFAULTS[0].1, 0x6A), (SETTINGS_FALLBACK, 0x79), (BOARD_FALLBACK, 0x78)]
                .map(|(spec, vk)| {
                    let key: global_hotkey::hotkey::HotKey = spec.parse().expect("parses");
                    mgr.register(key).unwrap_or_else(|e| panic!("register {spec}: {e}"));
                    (key.id(), vk)
                });

            let class: Vec<u16> = "global_hotkey_app".encode_utf16().chain(std::iter::once(0)).collect();
            let mut hwnd = std::ptr::null_mut();
            loop {
                hwnd = unsafe { FindWindowExW(std::ptr::null_mut(), hwnd, class.as_ptr(), std::ptr::null()) };
                if hwnd.is_null() {
                    tx.send(false).ok();
                    return;
                }
                if unsafe { GetWindowThreadProcessId(hwnd, std::ptr::null_mut()) == GetCurrentThreadId() } {
                    break;
                }
            }
            // Deliver to our own manager synchronously on its owning thread.
            for (id, vk) in binds {
                unsafe { SendMessageW(hwnd, WM_HOTKEY, id as _, vk << 16); }
            }

            let mut expected = binds.map(|(id, _)| id).to_vec();
            for _ in 0..200 {
                while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
                    if ev.state == HotKeyState::Pressed {
                        expected.retain(|id| *id != ev.id);
                    }
                }
                if expected.is_empty() { break; }
                thread::sleep(Duration::from_millis(10));
            }
            drop(mgr);
            tx.send(expected.is_empty()).ok();
        });
        let got = rx.recv_timeout(Duration::from_secs(10)).expect("worker timed out");
        worker.join().expect("worker thread panicked");
        assert!(got, "missing Pressed event for a menu or board shortcut");
    }
}
