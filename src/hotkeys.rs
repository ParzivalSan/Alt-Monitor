use crate::profiles::Hotkey;
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
    time::Duration,
};
use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN,
};

#[derive(Debug)]
pub enum HotkeyEvent {
    Pressed(u64),
    RegistrationFailed(u64, String),
}

enum Command {
    Replace(Vec<(u64, Hotkey)>),
    Stop,
}

pub struct HotkeyManager {
    commands: Sender<Command>,
    events: Receiver<HotkeyEvent>,
    last_bindings: Vec<(u64, Hotkey)>,
}

impl HotkeyManager {
    pub fn new() -> Self {
        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        thread::Builder::new()
            .name("ctrl-alt-monitor-hotkeys".into())
            .spawn(move || hotkey_thread(command_rx, event_tx))
            .expect("No se pudo iniciar el gestor de atajos");
        Self { commands: command_tx, events: event_rx, last_bindings: Vec::new() }
    }

    pub fn update(&mut self, bindings: Vec<(u64, Hotkey)>) {
        if bindings != self.last_bindings {
            self.last_bindings = bindings.clone();
            let _ = self.commands.send(Command::Replace(bindings));
        }
    }

    pub fn try_recv(&self) -> Result<HotkeyEvent, TryRecvError> {
        self.events.try_recv()
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

fn hotkey_thread(commands: Receiver<Command>, events: Sender<HotkeyEvent>) {
    let mut registered: HashMap<i32, u64> = HashMap::new();
    let mut message = MSG::default();

    loop {
        match commands.try_recv() {
            Ok(Command::Replace(bindings)) => {
                for id in registered.keys().copied().collect::<Vec<_>>() {
                    let _ = unsafe { UnregisterHotKey(None, id) };
                }
                registered.clear();

                for (index, (profile_id, hotkey)) in bindings.iter().enumerate() {
                    let id = (index as i32) + 1;
                    let Some(vk) = virtual_key(&hotkey.key) else {
                        let _ = events.send(HotkeyEvent::RegistrationFailed(*profile_id, "tecla no compatible".into()));
                        continue;
                    };
                    let mut modifiers = HOT_KEY_MODIFIERS(0);
                    if hotkey.alt { modifiers |= MOD_ALT; }
                    if hotkey.ctrl { modifiers |= MOD_CONTROL; }
                    if hotkey.shift { modifiers |= MOD_SHIFT; }
                    if hotkey.win { modifiers |= MOD_WIN; }

                    match unsafe { RegisterHotKey(None, id, modifiers, vk) } {
                        Ok(()) => { registered.insert(id, *profile_id); }
                        Err(error) => {
                            let _ = events.send(HotkeyEvent::RegistrationFailed(*profile_id, error.to_string()));
                        }
                    }
                }
            }
            Ok(Command::Stop) => {
                for id in registered.keys().copied() {
                    let _ = unsafe { UnregisterHotKey(None, id) };
                }
                return;
            }
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {}
        }

        while unsafe { PeekMessageW(&mut message, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool() {
            if let Some(profile_id) = registered.get(&(message.wParam.0 as i32)) {
                let _ = events.send(HotkeyEvent::Pressed(*profile_id));
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
}

fn virtual_key(key: &str) -> Option<u32> {
    let key = key.trim();
    if key.len() == 1 {
        let byte = key.as_bytes()[0].to_ascii_uppercase();
        return match byte {
            b'A'..=b'Z' | b'0'..=b'9' => Some(byte as u32),
            _ => None,
        };
    }
    if let Some(number) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&number) {
            return Some(0x70 + number - 1);
        }
    }
    if let Some(number) = key.strip_prefix("Num").and_then(|n| n.parse::<u32>().ok()) {
        if number <= 9 { return Some(0x60 + number); }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_letters_digits_function_and_numpad_keys() {
        assert_eq!(virtual_key("A"), Some(0x41));
        assert_eq!(virtual_key("7"), Some(0x37));
        assert_eq!(virtual_key("F12"), Some(0x7B));
        assert_eq!(virtual_key("Num3"), Some(0x63));
    }

    #[test]
    fn rejects_unsupported_keys() {
        assert_eq!(virtual_key("Escape"), None);
        assert_eq!(virtual_key("F25"), None);
    }
}
