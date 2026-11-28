//! Embedded fonts:
//! - JetBrains Mono (SIL OFL 1.1, see assets/fonts/OFL.txt)
//! - Noto Color Emoji, COLRv1 build (SIL OFL 1.1, see assets/fonts/noto-emoji/OFL.txt),
//!   behind the default-on `bundled-emoji` feature.
//!
//! Anything neither covers (CJK, Arabic, …) falls back to the system's installed fonts.

use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

pub const BOLD: &str = "wellterm-bold";
pub const ITALIC: &str = "wellterm-italic";
pub const BOLD_ITALIC: &str = "wellterm-bold-italic";
/// Color emoji first, then the regular text fonts.
pub const EMOJI: &str = "wellterm-emoji";

const REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
const BOLD_TTF: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf");
const ITALIC_TTF: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf");
const BOLD_ITALIC_TTF: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-BoldItalic.ttf");
#[cfg(feature = "bundled-emoji")]
const EMOJI_TTF: &[u8] = include_bytes!("../assets/fonts/noto-emoji/Noto-COLRv1.ttf");

/// egui's built-in monochrome emoji fonts. They would win over color emoji
/// (bundled or from the system), so the terminal fonts leave them out.
const MONOCHROME_EMOJI: &[&str] = &["NotoEmoji-Regular", "emoji-icon-font"];

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    // egui's other bundled fonts (Hack, Ubuntu for symbols like √) come first, so
    // text-presentation symbols (✓ ★ ▶) stay monochrome like the surrounding text.
    #[cfg_attr(not(feature = "bundled-emoji"), allow(unused_mut))]
    let mut fallbacks: Vec<String> = fonts
        .families
        .get(&FontFamily::Monospace)
        .into_iter()
        .flatten()
        .filter(|name| !MONOCHROME_EMOJI.contains(&name.as_str()))
        .cloned()
        .collect();
    // Then the color emoji font for everything that is an emoji by default (🎉 😀 🚀).
    #[cfg(feature = "bundled-emoji")]
    {
        fonts.font_data.insert(
            "noto-color-emoji".to_owned(),
            Arc::new(FontData::from_static(EMOJI_TTF)),
        );
        fallbacks.push("noto-color-emoji".to_owned());
    }

    for (key, bytes) in [
        ("jbm-regular", REGULAR_TTF),
        ("jbm-bold", BOLD_TTF),
        ("jbm-italic", ITALIC_TTF),
        ("jbm-bold-italic", BOLD_ITALIC_TTF),
    ] {
        fonts
            .font_data
            .insert(key.to_owned(), Arc::new(FontData::from_static(bytes)));
    }

    let family = |primary: &str| {
        let mut list = vec![primary.to_owned()];
        list.extend(fallbacks.iter().cloned());
        list
    };

    fonts
        .families
        .insert(FontFamily::Monospace, family("jbm-regular"));
    fonts
        .families
        .insert(FontFamily::Name(BOLD.into()), family("jbm-bold"));
    fonts
        .families
        .insert(FontFamily::Name(ITALIC.into()), family("jbm-italic"));
    fonts.families.insert(
        FontFamily::Name(BOLD_ITALIC.into()),
        family("jbm-bold-italic"),
    );
    #[cfg_attr(not(feature = "bundled-emoji"), allow(unused_mut))]
    let mut emoji = Vec::new();
    #[cfg(feature = "bundled-emoji")]
    emoji.push("noto-color-emoji".to_owned());
    emoji.extend(
        family("jbm-regular")
            .into_iter()
            .filter(|name| name != "noto-color-emoji"),
    );
    fonts.families.insert(FontFamily::Name(EMOJI.into()), emoji);

    // Use JetBrains Mono for the UI chrome (tab bar, menus) too.
    if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
        prop.retain(|name| !MONOCHROME_EMOJI.contains(&name.as_str()));
        prop.insert(0, "jbm-regular".to_owned());
        #[cfg(feature = "bundled-emoji")]
        prop.push("noto-color-emoji".to_owned());
    }

    ctx.set_fonts(fonts);
}
