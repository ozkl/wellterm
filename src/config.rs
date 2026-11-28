//! User configuration, read from a JSON file.
//!
//! Location (first match wins):
//! 1. `--config <path>` on the command line
//! 2. `$WELLTERM_CONFIG`
//! 3. Linux/macOS: `$XDG_CONFIG_HOME/wellterm/config.json`, else `~/.config/wellterm/config.json`
//!    Windows: `%APPDATA%\wellterm\config.json`
//!
//! Every field is optional; missing fields use the defaults below. The file is
//! watched and changes apply while wellterm is running.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use alacritty_terminal::vte::ansi::Rgb;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Font size in points.
    pub font_size: f32,
    /// Space between the window edges and the terminal text, in points.
    /// Either a number (all sides) or `{ "x": 8, "y": 4 }`.
    pub window_padding: Padding,
    pub colors: ColorsConfig,
    pub bell: BellConfig,
    /// Let programs set the tab/window title (OSC 0/1/2).
    pub allow_title_change: bool,
    /// Let programs copy to the clipboard (OSC 52). Reading the clipboard is never allowed.
    pub allow_clipboard_write: bool,
    /// Lines of history kept per tab.
    pub scrollback_lines: usize,
    /// "block", "beam" or "underline".
    pub cursor_style: CursorStyle,
    /// Draw bold text in bright colors (ANSI colors 0-7 become 8-15).
    pub bold_is_bright: bool,
    /// Program to run in new tabs. Defaults to your login shell.
    pub shell: Option<ShellConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            window_padding: Padding { x: 6.0, y: 6.0 },
            colors: ColorsConfig::default(),
            bell: BellConfig::default(),
            allow_title_change: true,
            allow_clipboard_write: true,
            scrollback_lines: 10_000,
            cursor_style: CursorStyle::Block,
            bold_is_bright: true,
            shell: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Padding {
    pub x: f32,
    pub y: f32,
}

impl<'de> Deserialize<'de> for Padding {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            All(f32),
            Axes {
                #[serde(default)]
                x: f32,
                #[serde(default)]
                y: f32,
            },
        }
        let p = match Raw::deserialize(d)? {
            Raw::All(v) => Padding { x: v, y: v },
            Raw::Axes { x, y } => Padding { x, y },
        };
        Ok(Padding {
            x: p.x.clamp(0.0, 200.0),
            y: p.y.clamp(0.0, 200.0),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorsConfig {
    pub foreground: HexColor,
    pub background: HexColor,
    pub cursor: HexColor,
    pub selection_background: HexColor,
    pub selection_foreground: HexColor,
    /// The 16 ANSI colors (black, red, green, yellow, blue, magenta, cyan, white,
    /// then the bright variants). Fewer than 16 entries override only the first ones.
    pub palette: Vec<HexColor>,
}

impl Default for ColorsConfig {
    fn default() -> Self {
        let c = |hex: u32| {
            HexColor(Rgb {
                r: (hex >> 16) as u8,
                g: (hex >> 8) as u8,
                b: hex as u8,
            })
        };
        Self {
            foreground: c(0xd4d7dd),
            background: c(0x16181d),
            cursor: c(0xf0c674),
            selection_background: c(0x3e4a5e),
            selection_foreground: c(0xf2f4f8),
            palette: [
                0x1d1f24, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xc8ccd4,
                0x5c6370, 0xff7b86, 0xb5e890, 0xffd68a, 0x7cc3ff, 0xdd98f0, 0x6fd3df, 0xf2f4f8,
            ]
            .into_iter()
            .map(c)
            .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BellConfig {
    /// Flash the terminal when a program rings the bell (`\a`).
    pub flash: bool,
    /// How long the flash fades out, in milliseconds.
    pub duration_ms: u64,
    /// Flash color; defaults to the foreground color.
    pub color: Option<HexColor>,
}

impl Default for BellConfig {
    fn default() -> Self {
        Self {
            flash: true,
            duration_ms: 150,
            color: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorStyle {
    Block,
    Beam,
    Underline,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellConfig {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
}

/// A color written as `"#rrggbb"` (the `#` is optional).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexColor(pub Rgb);

impl Serialize for HexColor {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let Rgb { r, g, b } = self.0;
        s.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}"))
    }
}

impl<'de> Deserialize<'de> for HexColor {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        parse_hex(&s).map(HexColor).ok_or_else(|| {
            serde::de::Error::custom(format!("invalid color {s:?}, expected \"#rrggbb\""))
        })
    }
}

fn parse_hex(s: &str) -> Option<Rgb> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Rgb {
        r: (v >> 16) as u8,
        g: (v >> 8) as u8,
        b: v as u8,
    })
}

impl Config {
    pub fn to_pretty_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("config serializes")
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut config: Config = serde_json::from_str(text).map_err(|e| e.to_string())?;
        config.font_size = config.font_size.clamp(4.0, 96.0);
        Ok(config)
    }

    /// Load the config file. A missing file means defaults; a broken one is an error.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}

/// Where the config file lives.
pub fn config_path() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--config" {
            return args.next().map(PathBuf::from);
        }
        if let Some(path) = arg.strip_prefix("--config=") {
            return Some(PathBuf::from(path));
        }
    }
    if let Some(path) = std::env::var_os("WELLTERM_CONFIG") {
        return Some(PathBuf::from(path));
    }
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.map(|b| b.join("wellterm").join("config.json"))
}

/// Polls the config file's modification time and flags changes.
pub struct Watcher {
    changed: Arc<AtomicBool>,
}

impl Watcher {
    pub fn spawn(path: PathBuf, ctx: eframe::egui::Context) -> Self {
        let changed = Arc::new(AtomicBool::new(false));
        let flag = changed.clone();
        let stamp = |p: &Path| -> Option<(SystemTime, u64)> {
            let m = std::fs::metadata(p).ok()?;
            Some((m.modified().ok()?, m.len()))
        };
        std::thread::Builder::new()
            .name("config watcher".into())
            .spawn(move || {
                let mut last = stamp(&path);
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    let now = stamp(&path);
                    if now != last {
                        last = now;
                        flag.store(true, Ordering::Release);
                        ctx.request_repaint();
                    }
                }
            })
            .expect("spawn config watcher");
        Self { changed }
    }

    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_object_is_default() {
        assert_eq!(Config::parse("{}").unwrap(), Config::default());
    }

    #[test]
    fn default_round_trips() {
        let json = Config::default().to_pretty_json();
        assert_eq!(Config::parse(&json).unwrap(), Config::default());
    }

    #[test]
    fn partial_config() {
        let c = Config::parse(
            r##"{
                "font_size": 16,
                "window_padding": 10,
                "colors": { "background": "#000000", "foreground": "ffffff" },
                "bell": { "flash": false },
                "allow_title_change": false
            }"##,
        )
        .unwrap();
        assert_eq!(c.font_size, 16.0);
        assert_eq!(c.window_padding, Padding { x: 10.0, y: 10.0 });
        assert_eq!(c.colors.background.0, Rgb { r: 0, g: 0, b: 0 });
        assert_eq!(
            c.colors.foreground.0,
            Rgb {
                r: 255,
                g: 255,
                b: 255
            }
        );
        assert_eq!(c.colors.cursor, ColorsConfig::default().cursor);
        assert!(!c.bell.flash);
        assert_eq!(c.bell.duration_ms, 150);
        assert!(!c.allow_title_change);
    }

    #[test]
    fn padding_axes() {
        let c = Config::parse(r#"{ "window_padding": { "x": 12, "y": 4 } }"#).unwrap();
        assert_eq!(c.window_padding, Padding { x: 12.0, y: 4.0 });
    }

    #[test]
    fn errors_are_reported() {
        let e = Config::parse(r#"{ "fontsize": 12 }"#).unwrap_err();
        assert!(e.contains("unknown field `fontsize`"), "{e}");
        let e = Config::parse(r#"{ "colors": { "background": "blue" } }"#).unwrap_err();
        assert!(e.contains("invalid color"), "{e}");
    }
}
