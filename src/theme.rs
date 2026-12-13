//! Overlay themes: the colours, panel opacity and corner rounding the overlay
//! is drawn with. A few built-in presets, plus your own saved themes (kept in
//! bunnycast.json with the other settings).

use egui::Color32;
use serde_json::{json, Map, Value};

/// Colour slots, in the order the theme editor shows them.
pub const PANEL: usize = 0;
pub const BORDER: usize = 1;
pub const TEXT: usize = 2;
pub const SUBTEXT: usize = 3;
pub const MUTED: usize = 4;
pub const ACCENT: usize = 5;
pub const UP: usize = 6;
pub const DOWN: usize = 7;
/// Team 1..8 follow.
pub const TEAM0: usize = 8;
pub const TEAMS: usize = 8;
pub const SLOTS: usize = TEAM0 + TEAMS;

/// (key in bunnycast.json, label in the editor)
pub const SLOT_NAMES: [(&str, &str); SLOTS] = [
    ("panel", "Panel"),
    ("border", "Border"),
    ("text", "Text"),
    ("subtext", "Second line"),
    ("muted", "Dim text"),
    ("accent", "Accent"),
    ("up", "Gain (up)"),
    ("down", "Loss (down)"),
    ("team1", "Team 1"),
    ("team2", "Team 2"),
    ("team3", "Team 3"),
    ("team4", "Team 4"),
    ("team5", "Team 5"),
    ("team6", "Team 6"),
    ("team7", "Team 7"),
    ("team8", "Team 8"),
];

pub const OPACITY_MIN: u32 = 20;
pub const OPACITY_MAX: u32 = 100;
pub const CORNERS_MAX: u32 = 24;

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    /// unmultiplied RGBA
    pub colors: [[u8; 4]; SLOTS],
    /// panel opacity, percent
    pub opacity: u32,
    /// corner radius at 1080p, pixels
    pub corners: u32,
}

impl Default for Theme {
    fn default() -> Self {
        presets().remove(0)
    }
}

impl Theme {
    pub fn color(&self, slot: usize) -> Color32 {
        let [r, g, b, a] = self.colors[slot];
        Color32::from_rgba_unmultiplied(r, g, b, a)
    }
    pub fn team(&self, i: usize) -> Color32 {
        self.color(TEAM0 + i % TEAMS)
    }
    pub fn hex(&self, slot: usize) -> String {
        to_hex(self.colors[slot])
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("name".into(), json!(self.name));
        for (i, (key, _)) in SLOT_NAMES.iter().enumerate() {
            m.insert((*key).into(), json!(self.hex(i)));
        }
        m.insert("opacity".into(), json!(self.opacity));
        m.insert("corners".into(), json!(self.corners));
        Value::Object(m)
    }

    /// Missing or bad values fall back to the default theme's.
    pub fn from_json(v: &Value) -> Option<Theme> {
        let o = v.as_object()?;
        let name = o.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Custom").to_string();
        let mut t = Theme { name, ..Theme::default() };
        for (i, (key, _)) in SLOT_NAMES.iter().enumerate() {
            if let Some(c) = o.get(*key).and_then(Value::as_str).and_then(parse_hex) {
                t.colors[i] = c;
            }
        }
        if let Some(x) = o.get("opacity").and_then(Value::as_u64) {
            t.opacity = (x as u32).clamp(OPACITY_MIN, OPACITY_MAX);
        }
        if let Some(x) = o.get("corners").and_then(Value::as_u64) {
            t.corners = (x as u32).min(CORNERS_MAX);
        }
        Some(t)
    }
}

/// "#rgb", "#rrggbb" or "#rrggbbaa" (the # is optional).
pub fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let s = s.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    if !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    match s.len() {
        3 => {
            let n = |i: usize| u8::from_str_radix(&s[i..i + 1], 16).ok().map(|x| x * 17);
            Some([n(0)?, n(1)?, n(2)?, 255])
        }
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

pub fn to_hex(c: [u8; 4]) -> String {
    if c[3] == 255 {
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
    }
}

/// Dark or light text, whichever reads better on `bg`.
pub fn ink_on(bg: Color32) -> Color32 {
    let l = 0.2126 * bg.r() as f32 + 0.7152 * bg.g() as f32 + 0.0722 * bg.b() as f32;
    if l > 150.0 {
        Color32::from_rgb(0x12, 0x14, 0x18)
    } else {
        Color32::from_rgb(0xf4, 0xf5, 0xf8)
    }
}

fn theme(name: &str, base: [&str; 8], teams: [&str; TEAMS], opacity: u32, corners: u32) -> Theme {
    let mut colors = [[0u8; 4]; SLOTS];
    for (i, h) in base.iter().chain(teams.iter()).enumerate() {
        colors[i] = parse_hex(h).expect("preset colour");
    }
    Theme { name: name.into(), colors, opacity, corners }
}

const TEAMS_DARK: [&str; TEAMS] = ["#4ea8ff", "#ff6b6b", "#ffd166", "#5ee096", "#c084fc", "#ff9f43", "#2dd4bf", "#f472b6"];

/// The built-in themes. The first is the default (the original dark glass look).
pub fn presets() -> Vec<Theme> {
    vec![
        //                 panel      border       text       second     dim          accent     gain       loss
        theme("Midnight", ["#0e1018", "#ffffff1a", "#f4f5f8", "#d2d6e0", "#f4f5f894", "#ff6fae", "#6ee7a0", "#ff8a8a"], TEAMS_DARK, 72, 12),
        theme(
            "Daylight",
            ["#f7f8fb", "#10182824", "#141821", "#384052", "#1418219c", "#e2457f", "#139a4f", "#d63838"],
            ["#2f7fe0", "#e04848", "#d29b00", "#1fa463", "#8b5cf6", "#e8741a", "#0d9d8e", "#d9468f"],
            90,
            12,
        ),
        theme(
            "Neon",
            ["#120a24", "#b46cff47", "#f6f0ff", "#dccdff", "#ecdfff8f", "#22e3ff", "#39ff9e", "#ff4f8b"],
            ["#3dafff", "#ff4f6d", "#ffe14d", "#39ff9e", "#c77dff", "#ff9a3d", "#22e3ff", "#ff5fd2"],
            80,
            8,
        ),
        theme("Carbon", ["#000000", "#ffffff17", "#ffffff", "#c9c9c9", "#ffffff80", "#ffffff", "#6ee7a0", "#ff8a8a"], TEAMS_DARK, 85, 0),
        theme("Sakura", ["#2a1420", "#ffb3d124", "#fff3f8", "#f6d2e2", "#fde6f08f", "#ff8fc0", "#8ff0b8", "#ff9a9a"], TEAMS_DARK, 76, 16),
        theme("Broadcast", ["#0b1a33", "#ffffff21", "#ffffff", "#cfd8ea", "#e6ecf899", "#ffc23d", "#6ee7a0", "#ff8a8a"], TEAMS_DARK, 90, 4),
    ]
}

pub fn is_preset(name: &str) -> bool {
    presets().iter().any(|p| p.name.eq_ignore_ascii_case(name.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hex_round_trip() {
        assert_eq!(parse_hex("#ff6fae"), Some([0xff, 0x6f, 0xae, 255]));
        assert_eq!(parse_hex("fff"), Some([255, 255, 255, 255]));
        assert_eq!(parse_hex("#ffffff1a"), Some([255, 255, 255, 0x1a]));
        assert_eq!(parse_hex("#ggg"), None);
        assert_eq!(to_hex([255, 255, 255, 0x1a]), "#ffffff1a");
        assert_eq!(to_hex([0, 1, 2, 255]), "#000102");
    }
    #[test]
    fn presets_parse_and_json_round_trip() {
        for p in presets() {
            assert_eq!(Theme::from_json(&p.to_json()).unwrap(), p);
        }
    }
}
