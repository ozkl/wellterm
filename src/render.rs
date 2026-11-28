//! Paint the terminal grid with egui's painter.
//!
//! Backgrounds are merged into runs per row, and consecutive ASCII cells with
//! the same style are laid out as one text galley. Anything else (wide chars,
//! combining marks, symbols from fallback fonts) is placed cell by cell so a
//! glyph with a different advance can never shift the rest of the line.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use eframe::egui::{
    self, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
    text::{LayoutJob, TextFormat},
};

use crate::colors::{Palette, dim, to_color32};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellMetrics {
    pub width: f32,
    pub height: f32,
    pub font_size: f32,
}

impl CellMetrics {
    pub fn measure(ctx: &egui::Context, font_size: f32) -> Self {
        let font_id = FontId::new(font_size, FontFamily::Monospace);
        let (width, height) =
            ctx.fonts_mut(|f| (f.glyph_width(&font_id, 'M'), f.row_height(&font_id)));
        // Snap the row height to physical pixels so rows tile without seams.
        let ppp = ctx.pixels_per_point();
        let height = (height * ppp).ceil() / ppp;
        Self {
            width,
            height,
            font_size,
        }
    }

    /// Size of one cell in physical pixels (reported to the PTY).
    pub fn pixels(&self, ppp: f32) -> (u16, u16) {
        (
            (self.width * ppp).round() as u16,
            (self.height * ppp).round() as u16,
        )
    }
}

pub fn font_family(bold: bool, italic: bool, emoji: bool) -> FontFamily {
    if emoji {
        return FontFamily::Name(crate::fonts::EMOJI.into());
    }
    match (bold, italic) {
        (false, false) => FontFamily::Monospace,
        (true, false) => FontFamily::Name(crate::fonts::BOLD.into()),
        (false, true) => FontFamily::Name(crate::fonts::ITALIC.into()),
        (true, true) => FontFamily::Name(crate::fonts::BOLD_ITALIC.into()),
    }
}

#[derive(Clone, PartialEq)]
struct TextStyle {
    fg: Color32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    /// Prefer the color emoji font over the text fonts.
    emoji: bool,
}

struct TextRun {
    row: usize,
    col: usize,
    text: String,
    style: TextStyle,
}

pub struct Frame<'a> {
    pub painter: &'a Painter,
    pub origin: Pos2,
    pub metrics: CellMetrics,
    pub palette: &'a Palette,
    pub focused: bool,
    /// Draw bold text with the bright variant of ANSI colors 0-7.
    pub bold_is_bright: bool,
}

impl Frame<'_> {
    fn snap(&self, v: f32) -> f32 {
        let ppp = self.painter.pixels_per_point();
        (v * ppp).round() / ppp
    }

    fn cell_rect(&self, row: usize, col: usize, cols: usize) -> Rect {
        let m = self.metrics;
        let x0 = self.snap(self.origin.x + col as f32 * m.width);
        let x1 = self.snap(self.origin.x + (col + cols) as f32 * m.width);
        let y0 = self.origin.y + row as f32 * m.height;
        Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y0 + m.height))
    }

    fn text_shape(&self, row: usize, col: usize, text: String, style: &TextStyle) -> Shape {
        let m = self.metrics;
        let stroke = |on: bool| {
            if on {
                Stroke::new((m.font_size / 14.0).max(1.0), style.fg)
            } else {
                Stroke::NONE
            }
        };
        let format = TextFormat {
            font_id: FontId::new(
                m.font_size,
                font_family(style.bold, style.italic, style.emoji),
            ),
            color: style.fg,
            underline: stroke(style.underline),
            strikethrough: stroke(style.strike),
            ..Default::default()
        };
        let job = LayoutJob::single_section(text, format);
        let galley = self.painter.layout_job(job);
        // Center the font's line box vertically inside the (pixel-snapped) cell.
        let dy = (m.height - galley.size().y) * 0.5;
        let pos = Pos2::new(
            self.origin.x + col as f32 * m.width,
            self.origin.y + row as f32 * m.height + dy,
        );
        Shape::galley(pos, galley, style.fg)
    }

    /// Paint the visible part of `term`.
    pub fn paint<T: alacritty_terminal::event::EventListener>(&self, term: &Term<T>) {
        let content = term.renderable_content();
        let colors = content.colors;
        let palette = self.palette;
        let default_bg = palette.resolve(Color::Named(NamedColor::Background), colors);
        let offset = content.display_offset as i32;
        let screen_lines = term.screen_lines();

        let cursor = content.cursor;
        let cursor_row = cursor.point.line.0 + offset;
        let cursor_visible = cursor.shape != CursorShape::Hidden
            && cursor_row >= 0
            && (cursor_row as usize) < screen_lines;
        let cursor_row = cursor_row.max(0) as usize;
        let mut cursor_cell: Option<(String, TextStyle, bool)> = None;

        let mut bg_shapes = Vec::new();
        let mut text_shapes = Vec::new();
        let mut bg_run: Option<(usize, usize, usize, Rgb)> = None; // row, start col, len, color
        let mut run: Option<TextRun> = None;
        // Non-ASCII cells, possibly joined into one emoji sequence across cells.
        let mut cluster: Option<TextRun> = None;

        let flush_bg = |bg_run: &mut Option<(usize, usize, usize, Rgb)>,
                        shapes: &mut Vec<Shape>| {
            if let Some((row, col, len, color)) = bg_run.take() {
                shapes.push(Shape::rect_filled(
                    self.cell_rect(row, col, len),
                    0.0,
                    to_color32(color),
                ));
            }
        };
        let flush_text = |run: &mut Option<TextRun>, shapes: &mut Vec<Shape>| {
            if let Some(r) = run.take()
                && (!r.text.trim_end().is_empty() || r.style.underline || r.style.strike)
            {
                shapes.push(self.text_shape(r.row, r.col, r.text, &r.style));
            }
        };

        for indexed in content.display_iter {
            let cell = indexed.cell;
            let point: Point = indexed.point;
            let row = (point.line.0 + offset) as usize;
            let col = point.column.0;
            let flags = cell.flags;

            if flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let width = if flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };

            let mut fg = palette.resolve(cell.fg, colors);
            let mut bg = palette.resolve(cell.bg, colors);
            if self.bold_is_bright && flags.contains(Flags::BOLD) {
                // Brighten the basic ANSI colors for bold text, like most terminals do.
                if let Color::Named(n) = cell.fg
                    && (n as usize) < 8
                {
                    fg = palette.resolve(Color::Named(n.to_bright()), colors);
                }
            }
            if flags.contains(Flags::DIM) {
                fg = dim(fg);
            }
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let selected = content.selection.is_some_and(|s| s.contains(point));
            if selected {
                fg = palette.selection_fg;
                bg = palette.selection_bg;
            }
            if flags.contains(Flags::HIDDEN) {
                fg = bg;
            }

            // Background runs.
            let extend = matches!(bg_run, Some((r, c, len, color)) if r == row && c + len == col && color == bg);
            if extend {
                if let Some(b) = bg_run.as_mut() {
                    b.2 += width;
                }
            } else {
                flush_bg(&mut bg_run, &mut bg_shapes);
                if bg != default_bg {
                    bg_run = Some((row, col, width, bg));
                }
            }

            let style = TextStyle {
                fg: to_color32(fg),
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strike: flags.contains(Flags::STRIKEOUT),
                emoji: false,
            };

            let zerowidth = cell.zerowidth();
            let mut text = String::new();
            text.push(if cell.c == '\t' { ' ' } else { cell.c });
            if let Some(extra) = zerowidth {
                text.extend(extra.iter());
            }

            if cursor_visible && row == cursor_row && col == cursor.point.column.0 {
                cursor_cell = Some((text.clone(), style.clone(), width == 2));
            }

            let simple = width == 1 && zerowidth.is_none() && (cell.c.is_ascii() || cell.c == '\t');
            if simple {
                flush_text(&mut cluster, &mut text_shapes);
                let continues = matches!(&run, Some(r) if r.row == row && r.col + r.text.len() == col && r.style == style);
                if continues {
                    if let Some(r) = run.as_mut() {
                        r.text.push_str(&text);
                    }
                } else {
                    flush_text(&mut run, &mut text_shapes);
                    run = Some(TextRun {
                        row,
                        col,
                        text,
                        style,
                    });
                }
            } else {
                flush_text(&mut run, &mut text_shapes);
                // Emoji sequences (ZWJ families, skin tones, flags) span several cells;
                // shape them as one string so the font can combine them into one glyph.
                match cluster.as_mut() {
                    Some(c) if c.row == row && joins_previous(&c.text, cell.c) => {
                        c.text.push_str(&text);
                    }
                    _ => {
                        flush_text(&mut cluster, &mut text_shapes);
                        let emoji = is_emoji(&text);
                        cluster = Some(TextRun {
                            row,
                            col,
                            text,
                            style: TextStyle { emoji, ..style },
                        });
                    }
                }
            }
        }
        flush_bg(&mut bg_run, &mut bg_shapes);
        flush_text(&mut run, &mut text_shapes);
        flush_text(&mut cluster, &mut text_shapes);

        self.painter.extend(bg_shapes);
        self.painter.extend(text_shapes);

        // Cursor.
        if !cursor_visible {
            return;
        }
        let (text, style, wide) = cursor_cell.unwrap_or_else(|| {
            (
                " ".to_owned(),
                TextStyle {
                    fg: Color32::BLACK,
                    bold: false,
                    italic: false,
                    underline: false,
                    strike: false,
                    emoji: false,
                },
                false,
            )
        });
        let rect = self.cell_rect(cursor_row, cursor.point.column.0, if wide { 2 } else { 1 });
        let cursor_color = to_color32(colors[NamedColor::Cursor].unwrap_or(palette.cursor));
        let thickness = (self.metrics.font_size / 8.0).max(2.0);
        match (cursor.shape, self.focused) {
            (CursorShape::Block, true) => {
                self.painter.rect_filled(rect, 0.0, cursor_color);
                let style = TextStyle {
                    emoji: is_emoji(&text),
                    fg: to_color32(default_bg),
                    ..style
                };
                self.painter
                    .add(self.text_shape(cursor_row, cursor.point.column.0, text, &style));
            }
            (CursorShape::Beam, _) => {
                let r = Rect::from_min_size(rect.min, Vec2::new(thickness * 0.75, rect.height()));
                self.painter.rect_filled(r, 0.0, cursor_color);
            }
            (CursorShape::Underline, _) => {
                let r = Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - thickness), rect.max);
                self.painter.rect_filled(r, 0.0, cursor_color);
            }
            _ => {
                self.painter.rect_stroke(
                    rect.shrink(0.5),
                    0.0,
                    Stroke::new(1.0, cursor_color),
                    StrokeKind::Inside,
                );
            }
        }
    }
}

const ZWJ: char = '\u{200D}';
const VS16: char = '\u{FE0F}';

fn is_regional_indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn is_skin_tone(c: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&c)
}

/// Does `next` continue the emoji sequence in `prev` (which spans earlier cells)?
fn joins_previous(prev: &str, next: char) -> bool {
    if prev.ends_with(ZWJ) || is_skin_tone(next) {
        return true;
    }
    // Flags are pairs of regional indicators.
    if is_regional_indicator(next) {
        let trailing = prev
            .chars()
            .rev()
            .take_while(|&c| is_regional_indicator(c))
            .count();
        return trailing % 2 == 1;
    }
    false
}

/// Should this text be drawn with the color emoji font first?
///
/// True for characters whose default presentation is emoji, and for anything
/// followed by the emoji variation selector (U+FE0F), e.g. `⚠️` or `❤️`.
pub fn is_emoji(text: &str) -> bool {
    let Some(c) = text.chars().next() else {
        return false;
    };
    text.contains(VS16) || is_emoji_presentation(c)
}

/// Unicode `Emoji_Presentation=Yes` (emoji-data.txt), compacted: the BMP list is
/// exact, and the supplementary emoji blocks are taken whole.
fn is_emoji_presentation(c: char) -> bool {
    const BMP: &[(u32, u32)] = &[
        (0x231A, 0x231B),
        (0x23E9, 0x23EC),
        (0x23F0, 0x23F0),
        (0x23F3, 0x23F3),
        (0x25FD, 0x25FE),
        (0x2614, 0x2615),
        (0x2648, 0x2653),
        (0x267F, 0x267F),
        (0x2693, 0x2693),
        (0x26A1, 0x26A1),
        (0x26AA, 0x26AB),
        (0x26BD, 0x26BE),
        (0x26C4, 0x26C5),
        (0x26CE, 0x26CE),
        (0x26D4, 0x26D4),
        (0x26EA, 0x26EA),
        (0x26F2, 0x26F3),
        (0x26F5, 0x26F5),
        (0x26FA, 0x26FA),
        (0x26FD, 0x26FD),
        (0x2705, 0x2705),
        (0x270A, 0x270B),
        (0x2728, 0x2728),
        (0x274C, 0x274C),
        (0x274E, 0x274E),
        (0x2753, 0x2755),
        (0x2757, 0x2757),
        (0x2795, 0x2797),
        (0x27B0, 0x27B0),
        (0x27BF, 0x27BF),
        (0x2B1B, 0x2B1C),
        (0x2B50, 0x2B50),
        (0x2B55, 0x2B55),
    ];
    let c = c as u32;
    match c {
        0x1F1E6..=0x1F1FF | 0x1F300..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F900..=0x1FAFF => true,
        0x1F004 | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A | 0x1F201 | 0x1F21A | 0x1F22F => true,
        0x1F232..=0x1F236 | 0x1F238..=0x1F23A | 0x1F250..=0x1F251 => true,
        _ => BMP.iter().any(|&(lo, hi)| (lo..=hi).contains(&c)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_presentation() {
        assert!(is_emoji("😀"));
        assert!(is_emoji("⚡"));
        assert!(is_emoji("⚠\u{FE0F}"));
        assert!(!is_emoji("⚠"));
        assert!(!is_emoji("★"));
        assert!(!is_emoji("a"));
    }

    #[test]
    fn sequences_join() {
        assert!(joins_previous("👨\u{200D}", '👩'));
        assert!(joins_previous("👍", '\u{1F3FD}'));
        assert!(joins_previous("\u{1F1F9}", '\u{1F1F7}')); // 🇹 + 🇷
        assert!(!joins_previous("\u{1F1F9}\u{1F1F7}", '\u{1F1FA}')); // next flag starts fresh
        assert!(!joins_previous("😀", '😀'));
    }
}
