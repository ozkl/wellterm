//! Translate egui keyboard and mouse input into the byte sequences a
//! terminal application expects (xterm conventions).

use alacritty_terminal::term::TermMode;
use eframe::egui::{Key, Modifiers, PointerButton};

/// xterm modifier parameter: 1 + shift + 2*alt + 4*ctrl.
fn modifier_param(m: Modifiers) -> u8 {
    1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8
}

fn csi_letter(letter: char, m: Modifiers, app_mode: bool) -> Vec<u8> {
    let p = modifier_param(m);
    if p > 1 {
        format!("\x1b[1;{p}{letter}").into_bytes()
    } else if app_mode {
        format!("\x1bO{letter}").into_bytes()
    } else {
        format!("\x1b[{letter}").into_bytes()
    }
}

fn csi_tilde(n: u8, m: Modifiers) -> Vec<u8> {
    let p = modifier_param(m);
    if p > 1 {
        format!("\x1b[{n};{p}~").into_bytes()
    } else {
        format!("\x1b[{n}~").into_bytes()
    }
}

fn with_alt(m: Modifiers, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 1);
    if m.alt {
        out.push(0x1b);
    }
    out.extend_from_slice(bytes);
    out
}

/// Bytes for a key press that doesn't produce plain text (or that the terminal
/// treats specially, like Ctrl+letter). `None` means "not handled here".
pub fn key_to_bytes(key: Key, m: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    let bytes = match key {
        Key::ArrowUp => csi_letter('A', m, app_cursor),
        Key::ArrowDown => csi_letter('B', m, app_cursor),
        Key::ArrowRight => csi_letter('C', m, app_cursor),
        Key::ArrowLeft => csi_letter('D', m, app_cursor),
        Key::Home => csi_letter('H', m, app_cursor),
        Key::End => csi_letter('F', m, app_cursor),
        Key::Insert => csi_tilde(2, m),
        Key::Delete => csi_tilde(3, m),
        Key::PageUp => csi_tilde(5, m),
        Key::PageDown => csi_tilde(6, m),
        Key::F1 => csi_letter('P', m, true),
        Key::F2 => csi_letter('Q', m, true),
        Key::F3 => csi_letter('R', m, true),
        Key::F4 => csi_letter('S', m, true),
        Key::F5 => csi_tilde(15, m),
        Key::F6 => csi_tilde(17, m),
        Key::F7 => csi_tilde(18, m),
        Key::F8 => csi_tilde(19, m),
        Key::F9 => csi_tilde(20, m),
        Key::F10 => csi_tilde(21, m),
        Key::F11 => csi_tilde(23, m),
        Key::F12 => csi_tilde(24, m),
        Key::Enter => with_alt(m, b"\r"),
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => with_alt(m, b"\t"),
        Key::Backspace if m.ctrl => with_alt(m, b"\x08"),
        Key::Backspace => with_alt(m, b"\x7f"),
        Key::Escape => b"\x1b".to_vec(),
        _ if m.ctrl => return ctrl_key(key, m),
        _ => return None,
    };
    Some(bytes)
}

/// Ctrl+key → C0 control code.
fn ctrl_key(key: Key, m: Modifiers) -> Option<Vec<u8>> {
    let code = match key {
        Key::Space | Key::Num2 => 0x00,
        Key::OpenBracket | Key::Num3 => 0x1b,
        Key::Backslash | Key::Num4 => 0x1c,
        Key::CloseBracket | Key::Num5 => 0x1d,
        Key::Num6 => 0x1e,
        Key::Slash | Key::Minus | Key::Num7 => 0x1f,
        Key::Num8 => 0x7f,
        _ => {
            let name = key.name();
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphabetic() => (c.to_ascii_lowercase() as u8) & 0x1f,
                _ => return None,
            }
        }
    };
    Some(with_alt(m, &[code]))
}

/// Encode a mouse event for applications that enabled mouse reporting.
/// `button`: 0 left, 1 middle, 2 right, 3 release (legacy), 64/65 wheel up/down.
pub fn mouse_report(
    mode: TermMode,
    button: u8,
    pressed: bool,
    motion: bool,
    col: usize,
    row: usize,
    m: Modifiers,
) -> Option<Vec<u8>> {
    let mut code = button;
    if m.shift {
        code += 4;
    }
    if m.alt {
        code += 8;
    }
    if m.ctrl {
        code += 16;
    }
    if motion {
        code += 32;
    }
    let (x, y) = (col + 1, row + 1);
    if mode.contains(TermMode::SGR_MOUSE) {
        let suffix = if pressed { 'M' } else { 'm' };
        Some(format!("\x1b[<{code};{x};{y}{suffix}").into_bytes())
    } else {
        // Legacy X10/normal encoding; release is reported as button 3.
        if !pressed {
            code = (code & !0b11) | 3;
        }
        if x > 223 || y > 223 {
            return None;
        }
        Some(vec![
            0x1b,
            b'[',
            b'M',
            32 + code,
            32 + x as u8,
            32 + y as u8,
        ])
    }
}

pub fn mouse_button_code(button: PointerButton) -> Option<u8> {
    match button {
        PointerButton::Primary => Some(0),
        PointerButton::Middle => Some(1),
        PointerButton::Secondary => Some(2),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;
    const CTRL: Modifiers = Modifiers::CTRL;

    fn key(k: Key, m: Modifiers) -> Vec<u8> {
        key_to_bytes(k, m, TermMode::empty()).unwrap()
    }

    #[test]
    fn arrows_follow_cursor_mode() {
        assert_eq!(key(Key::ArrowUp, NONE), b"\x1b[A");
        assert_eq!(
            key_to_bytes(Key::ArrowUp, NONE, TermMode::APP_CURSOR).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(key(Key::ArrowLeft, CTRL), b"\x1b[1;5D");
    }

    #[test]
    fn control_keys() {
        assert_eq!(key(Key::C, CTRL), [0x03]);
        assert_eq!(key(Key::D, CTRL), [0x04]);
        assert_eq!(key(Key::Space, CTRL), [0x00]);
        assert_eq!(key(Key::OpenBracket, CTRL), [0x1b]);
        assert_eq!(key(Key::A, CTRL | Modifiers::ALT), [0x1b, 0x01]);
        assert_eq!(key(Key::Enter, NONE), b"\r");
        assert_eq!(key(Key::Backspace, NONE), b"\x7f");
        assert_eq!(key(Key::Tab, Modifiers::SHIFT), b"\x1b[Z");
        assert_eq!(key(Key::F5, NONE), b"\x1b[15~");
        assert_eq!(key(Key::Delete, Modifiers::SHIFT), b"\x1b[3;2~");
    }

    #[test]
    fn plain_letters_are_left_to_text_events() {
        assert!(key_to_bytes(Key::A, NONE, TermMode::empty()).is_none());
    }

    #[test]
    fn mouse_encodings() {
        let sgr = mouse_report(TermMode::SGR_MOUSE, 0, true, false, 4, 9, NONE).unwrap();
        assert_eq!(sgr, b"\x1b[<0;5;10M");
        let sgr_up = mouse_report(TermMode::SGR_MOUSE, 0, false, false, 4, 9, NONE).unwrap();
        assert_eq!(sgr_up, b"\x1b[<0;5;10m");
        let legacy = mouse_report(TermMode::empty(), 0, false, false, 0, 0, NONE).unwrap();
        assert_eq!(legacy, [0x1b, b'[', b'M', 32 + 3, 33, 33]);
    }
}
