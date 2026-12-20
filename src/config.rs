use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_BACK, VK_DELETE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SPACE, VK_TAB, VK_UP,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OsdPosition {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

impl OsdPosition {
    pub const ALL: [OsdPosition; 4] = [
        OsdPosition::BottomRight,
        OsdPosition::BottomLeft,
        OsdPosition::TopRight,
        OsdPosition::TopLeft,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OsdPosition::BottomRight => "Bottom Right",
            OsdPosition::BottomLeft => "Bottom Left",
            OsdPosition::TopRight => "Top Right",
            OsdPosition::TopLeft => "Top Left",
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub hotkey: Option<String>,
    #[serde(default = "default_true")]
    pub show_osd: bool,
    #[serde(default)]
    pub osd_position: OsdPosition,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            device: None,
            hotkey: None,
            show_osd: true,
            osd_position: OsdPosition::default(),
        }
    }
}

fn config_path() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA").ok_or("%APPDATA% is not set")?;
    Ok(PathBuf::from(appdata).join("OxideSound").join("config.json"))
}

impl Config {
    /// Loads the config; a missing or unreadable file yields the default config.
    pub fn load() -> Config {
        config_path()
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = config_path()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, json).map_err(|e| format!("Failed to write {}: {e}", path.display()))
    }
}

/// Named (non letter/digit/function) keys, with their canonical display names.
const KEYS: &[(&str, u16)] = &[
    ("Space", VK_SPACE),
    ("Enter", VK_RETURN),
    ("Tab", VK_TAB),
    ("Esc", VK_ESCAPE),
    ("Backspace", VK_BACK),
    ("Delete", VK_DELETE),
    ("Insert", VK_INSERT),
    ("Home", VK_HOME),
    ("End", VK_END),
    ("PageUp", VK_PRIOR),
    ("PageDown", VK_NEXT),
    ("Up", VK_UP),
    ("Down", VK_DOWN),
    ("Left", VK_LEFT),
    ("Right", VK_RIGHT),
];

/// Parses a combo such as `Ctrl+Alt+S` into `(modifiers, virtual key)`.
pub fn parse_hotkey(combo: &str) -> Result<(u32, u32), String> {
    let mut mods = 0u32;
    let mut key: Option<u32> = None;

    for part in combo.split('+').map(str::trim) {
        if part.is_empty() {
            return Err(format!("Invalid hotkey \"{combo}\": empty component"));
        }
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" | "meta" => mods |= MOD_WIN,
            _ => {
                if key.is_some() {
                    return Err(format!("Invalid hotkey \"{combo}\": more than one non-modifier key"));
                }
                key = Some(parse_key(&lower).ok_or_else(|| format!("Invalid hotkey \"{combo}\": unknown key \"{part}\""))?);
            }
        }
    }

    let key = key.ok_or_else(|| format!("Invalid hotkey \"{combo}\": no key specified"))?;
    if mods == 0 {
        return Err(format!("Invalid hotkey \"{combo}\": at least one modifier (Ctrl, Alt, Shift, Win) is required"));
    }
    Ok((mods | MOD_NOREPEAT, key))
}

fn parse_key(name: &str) -> Option<u32> {
    let bytes = name.as_bytes();
    if bytes.len() == 1 {
        let c = bytes[0];
        if c.is_ascii_lowercase() {
            return Some(c.to_ascii_uppercase() as u32);
        }
        if c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(VK_F1 as u32 + n - 1);
        }
    }
    let name = match name {
        "return" => "enter",
        "escape" => "esc",
        "del" => "delete",
        "ins" => "insert",
        other => other,
    };
    KEYS.iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|&(_, vk)| vk as u32)
}

/// Inverse of `parse_key`: the display name for a virtual-key code.
pub fn key_name(vk: u32) -> Option<String> {
    let f1 = VK_F1 as u32;
    match vk {
        0x41..=0x5A | 0x30..=0x39 => Some((vk as u8 as char).to_string()),
        v if (f1..f1 + 24).contains(&v) => Some(format!("F{}", v - f1 + 1)),
        v => KEYS.iter().find(|&&(_, k)| k as u32 == v).map(|&(n, _)| n.to_string()),
    }
}
