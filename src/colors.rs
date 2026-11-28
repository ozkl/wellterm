//! Color palette and resolution of terminal colors to egui colors.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use eframe::egui::Color32;

use crate::config::ColorsConfig;

pub struct Palette {
    /// 0..16 ANSI colors, 16..232 color cube, 232..256 grayscale ramp.
    indexed: [Rgb; 256],
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub selection_bg: Rgb,
    pub selection_fg: Rgb,
}

impl Default for Palette {
    fn default() -> Self {
        Self::from_config(&ColorsConfig::default())
    }
}

impl Palette {
    pub fn from_config(c: &ColorsConfig) -> Self {
        let defaults = ColorsConfig::default();
        let mut indexed = [Rgb::default(); 256];
        for (i, slot) in indexed.iter_mut().take(16).enumerate() {
            *slot = c.palette.get(i).unwrap_or(&defaults.palette[i]).0;
        }

        // 6x6x6 color cube, same levels as xterm.
        let level = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
        for i in 0..216 {
            indexed[16 + i] = Rgb {
                r: level(i / 36),
                g: level((i / 6) % 6),
                b: level(i % 6),
            };
        }
        // Grayscale ramp.
        for i in 0..24 {
            let v = (8 + i * 10) as u8;
            indexed[232 + i] = Rgb { r: v, g: v, b: v };
        }

        Self {
            indexed,
            foreground: c.foreground.0,
            background: c.background.0,
            cursor: c.cursor.0,
            selection_bg: c.selection_background.0,
            selection_fg: c.selection_foreground.0,
        }
    }
    /// Default value for a color slot, used when the program has not overridden it (OSC 4/10/11).
    pub fn rgb_for_index(&self, index: usize) -> Rgb {
        match index {
            0..=255 => self.indexed[index],
            i if i == NamedColor::Foreground as usize => self.foreground,
            i if i == NamedColor::Background as usize => self.background,
            i if i == NamedColor::Cursor as usize => self.cursor,
            i if i == NamedColor::BrightForeground as usize => self.indexed[15],
            i if i == NamedColor::DimForeground as usize => dim(self.foreground),
            i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
                dim(self.indexed[i - NamedColor::DimBlack as usize])
            }
            _ => self.foreground,
        }
    }

    /// Resolve a cell color, honoring palette overrides the program set.
    pub fn resolve(&self, color: Color, overrides: &Colors) -> Rgb {
        match color {
            Color::Spec(rgb) => rgb,
            Color::Indexed(i) => overrides[i as usize].unwrap_or(self.indexed[i as usize]),
            Color::Named(n) => overrides[n].unwrap_or_else(|| self.rgb_for_index(n as usize)),
        }
    }
}

pub fn dim(c: Rgb) -> Rgb {
    Rgb {
        r: (c.r as u16 * 2 / 3) as u8,
        g: (c.g as u16 * 2 / 3) as u8,
        b: (c.b as u16 * 2 / 3) as u8,
    }
}

pub fn to_color32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}
