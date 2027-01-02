use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDisplay {
    pub device: String,
    pub width: u32,
    pub height: u32,
    pub refresh_rate: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: String,
}

impl Hotkey {
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl { parts.push("Ctrl"); }
        if self.alt { parts.push("Alt"); }
        if self.shift { parts.push("Shift"); }
        if self.win { parts.push("Win"); }
        parts.push(&self.key);
        parts.join(" + ")
    }

    pub fn is_valid(&self) -> bool {
        let key = self.key.trim();
        let single_character = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric());
        let function_key = key.strip_prefix('F').is_some_and(|n| {
            n.parse::<u8>().is_ok_and(|value| (1..=24).contains(&value))
        });
        let numpad_key = key.strip_prefix("Num").is_some_and(|n| {
            n.parse::<u8>().is_ok_and(|value| value <= 9)
        });
        (self.ctrl || self.alt || self.shift || self.win)
            && (single_character || function_key || numpad_key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayProfile {
    pub id: u64,
    pub name: String,
    pub displays: Vec<SavedDisplay>,
    #[serde(default)]
    pub ccd: Option<super::ccd::CcdSnapshot>,
    pub hotkey: Option<Hotkey>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ProfileStore {
    pub profiles: Vec<DisplayProfile>,
    next_id: u64,
}

impl ProfileStore {
    pub fn load() -> Self {
        let Some(path) = config_path() else { return Self::default() };
        match fs::read_to_string(path) {
            Ok(data) => serde_json::from_str(&data).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = config_path().ok_or("No se pudo determinar la carpeta de configuración")?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let data = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, data).map_err(|e| e.to_string())
    }

    pub fn add(&mut self, name: String, displays: Vec<SavedDisplay>, ccd: Option<super::ccd::CcdSnapshot>) {
        self.next_id = self.next_id.max(self.profiles.iter().map(|p| p.id).max().unwrap_or(0)) + 1;
        self.profiles.push(DisplayProfile { id: self.next_id, name, displays, ccd, hotkey: None });
    }
}

fn config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|path| path.join("CTRL-ALT-MONITOR").join("profiles.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_requires_modifier_and_single_key() {
        let valid = Hotkey { ctrl: true, alt: true, shift: false, win: false, key: "G".into() };
        assert!(valid.is_valid());
        let invalid = Hotkey { ctrl: false, alt: false, shift: false, win: false, key: "G".into() };
        assert!(!invalid.is_valid());
    }

    #[test]
    fn hotkey_accepts_function_and_numpad_keys() {
        let function = Hotkey { ctrl: true, alt: false, shift: false, win: false, key: "F12".into() };
        let numpad = Hotkey { ctrl: false, alt: true, shift: false, win: false, key: "Num7".into() };
        assert!(function.is_valid());
        assert!(numpad.is_valid());
    }

    #[test]
    fn hotkey_rejects_invalid_function_key() {
        let invalid = Hotkey { ctrl: true, alt: false, shift: false, win: false, key: "F25".into() };
        assert!(!invalid.is_valid());
    }

    #[test]
    fn hotkey_label_uses_selected_modifiers() {
        let hotkey = Hotkey { ctrl: true, alt: false, shift: true, win: false, key: "F".into() };
        assert_eq!(hotkey.label(), "Ctrl + Shift + F");
    }
}
