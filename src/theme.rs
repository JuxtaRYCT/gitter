//! Colors, icons and settings.

use ratatui::style::Color;
use std::path::PathBuf;

pub struct Theme {
    pub text: Color,
    pub soft: Color,
    pub dim: Color,
    pub faint: Color,
    pub edge: Color,
    pub raised: Color,
    pub select: Color,
    pub over: Color,
    pub ink: Color,
    pub accent: Color,
    pub blue: Color,
    pub violet: Color,
    pub green: Color,
    pub yellow: Color,
    pub red: Color,
    pub cyan: Color,
    pub add: Color,
    pub del: Color,
    pub add_strong: Color,
    pub del_strong: Color,
    /// The first is for the branch you are on.
    pub lanes: [Color; 8],
    /// From old to new, for blame and the calendar.
    pub heat: [Color; 6],
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Theme {
    pub fn named(name: &str) -> Theme {
        match name {
            "light" => Theme {
                text: rgb(0x1f2540), soft: rgb(0x4a5478), dim: rgb(0x6d7899), faint: rgb(0x9aa4c0), edge: rgb(0xc3cade), raised: rgb(0xe3e8f5), select: rgb(0xd5dcf2), over: rgb(0xedf0f9), ink: rgb(0xffffff),
                accent: rgb(0xc93a82), blue: rgb(0x2f66c9), violet: rgb(0x7747bd), green: rgb(0x23804f), yellow: rgb(0x8a6d00), red: rgb(0xc2334a), cyan: rgb(0x17798c),
                add: rgb(0xdff5e6), del: rgb(0xfbe3e7), add_strong: rgb(0xb0e5c3), del_strong: rgb(0xf5bcc6),
                lanes: [rgb(0xc93a82), rgb(0x2f66c9), rgb(0x7747bd), rgb(0x17798c), rgb(0x23804f), rgb(0x9c4f9f), rgb(0x4d74a8), rgb(0x8a6d00)],
                heat: [rgb(0xe3e8f5), rgb(0xc9d6f5), rgb(0x9db6ee), rgb(0xa98be0), rgb(0xd06bb0), rgb(0xc93a82)],
            },
            "terminal" => Theme {
                text: Color::Reset, soft: Color::Gray, dim: Color::DarkGray, faint: Color::DarkGray, edge: Color::DarkGray, raised: Color::Black, select: Color::Black, over: Color::Black, ink: Color::Black,
                accent: Color::Magenta, blue: Color::Blue, violet: Color::LightMagenta, green: Color::Green, yellow: Color::Yellow, red: Color::Red, cyan: Color::Cyan,
                add: Color::Reset, del: Color::Reset, add_strong: Color::Black, del_strong: Color::Black,
                lanes: [Color::Magenta, Color::Blue, Color::Cyan, Color::Green, Color::LightMagenta, Color::LightBlue, Color::Yellow, Color::LightCyan],
                heat: [Color::DarkGray, Color::Blue, Color::LightBlue, Color::LightMagenta, Color::Magenta, Color::LightRed],
            },
            _ => Theme {
                text: rgb(0xdde4f5), soft: rgb(0x9aa7c7), dim: rgb(0x7785a6), faint: rgb(0x56648c), edge: rgb(0x2f3b61), raised: rgb(0x222c4a), select: rgb(0x2a3560), over: rgb(0x182140), ink: rgb(0x0b1020),
                accent: rgb(0xff6fb5), blue: rgb(0x6ea8ff), violet: rgb(0xb084f0), green: rgb(0x7fd6a0), yellow: rgb(0xf0dc82), red: rgb(0xff6b7d), cyan: rgb(0x6fd6e8),
                add: rgb(0x12301f), del: rgb(0x361522), add_strong: rgb(0x1f5c3a), del_strong: rgb(0x6e2440),
                lanes: [rgb(0xff6fb5), rgb(0x6ea8ff), rgb(0xb084f0), rgb(0x6fd6e8), rgb(0x7fd6a0), rgb(0xff9ccd), rgb(0x9cc4ff), rgb(0xcdb2f7)],
                heat: [rgb(0x1b2442), rgb(0x2c4a85), rgb(0x4f7fd6), rgb(0x8f7cf0), rgb(0xd070d8), rgb(0xff6fb5)],
            },
        }
    }
}

/// Icons from a Nerd Font, or plain characters that every font has.
pub struct Icons {
    pub branch: &'static str,
    pub cloud: &'static str,
    pub get: &'static str,
    pub tag: &'static str,
    pub stash: &'static str,
    pub tree: &'static str,
    pub pull: &'static str,
    pub open: &'static str,
    pub shut: &'static str,
    pub left: &'static str,
    pub right: &'static str,
    pub check: &'static str,
    pub on: &'static str,
    pub off: &'static str,
    pub warn: &'static str,
    pub search: &'static str,
}

impl Icons {
    pub fn new(nerd: bool) -> Icons {
        if nerd {
            Icons { branch: "\u{f062c}", cloud: "\u{f0160}", get: "\u{f01da}", tag: "\u{f04f9}", stash: "\u{f03d6}", tree: "\u{f0645}", pull: "\u{f04c2}", open: "\u{f0140}", shut: "\u{f0142}", left: "\u{e0b6}", right: "\u{e0b4}", check: "\u{f012c}", on: "\u{f0132}", off: "\u{f0131}", warn: "\u{f0026}", search: "\u{f0349}" }
        } else {
            Icons { branch: "⑂", cloud: "☁", get: "↓", tag: "#", stash: "≡", tree: "/", pull: "⇄", open: "▾", shut: "▸", left: "▐", right: "▌", check: "✓", on: "■", off: "□", warn: "!", search: "/" }
        }
    }
}

pub struct Settings {
    pub theme: String,
    pub nerd: bool,
    pub animation: bool,
    pub pulls: bool,
    pub server: bool,
    pub mouse: bool,
}

pub fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("gitter").join("config"))
}

impl Settings {
    /// From the file, then from GITTER_THEME, GITTER_ICONS and so on. Gives back what it did not understand.
    pub fn load() -> (Settings, Vec<String>) {
        let full = std::env::var("COLORTERM").is_ok_and(|c| c.contains("truecolor") || c.contains("24bit"));
        let mut s = Settings { theme: if full { "bluehour" } else { "terminal" }.into(), nerd: false, animation: true, pulls: true, server: true, mouse: true };
        let mut wrong = vec![];
        let file = config_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        for line in file.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty()) {
            let (key, value) = line.split_once('=').map(|(k, v)| (k.trim(), v.trim().trim_matches('"'))).unwrap_or((line, ""));
            if !s.set(key, value) {
                wrong.push(line.to_string());
            }
        }
        for key in ["theme", "icons", "animation", "pull_requests", "check_server", "mouse"] {
            if let Ok(value) = std::env::var(format!("GITTER_{}", key.to_uppercase())) {
                s.set(key, &value);
            }
        }
        (s, wrong)
    }

    fn set(&mut self, key: &str, value: &str) -> bool {
        let yes = match value {
            "on" | "true" | "yes" | "1" => Some(true),
            "off" | "false" | "no" | "0" => Some(false),
            _ => None,
        };
        match (key, value, yes) {
            ("theme", "bluehour" | "terminal" | "light", _) => self.theme = value.into(),
            ("icons", "nerd" | "plain", _) => self.nerd = value == "nerd",
            ("animation", _, Some(y)) => self.animation = y,
            ("pull_requests", _, Some(y)) => self.pulls = y,
            ("check_server", _, Some(y)) => self.server = y,
            ("mouse", _, Some(y)) => self.mouse = y,
            _ => return false,
        }
        true
    }
}
