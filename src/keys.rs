//! Turns key presses into the bytes a terminal would send to the shell.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub fn encode(key: &KeyEvent, app_cursor: bool) -> Vec<u8> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    // xterm modifier parameter: 1 + shift(1) + alt(2) + ctrl(4)
    let modifier = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let csi_letter = |letter: char| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{letter}").into_bytes()
        }
    };
    let csi_tilde = |n: u8| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[{n};{modifier}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };

    let mut alt_prefix = alt;
    let bytes: Vec<u8> = match key.code {
        KeyCode::Char(c) => {
            let control = if ctrl {
                match c {
                    '@' | ' ' | '2' => Some(0),
                    'a'..='z' => Some(c as u8 - b'a' + 1),
                    'A'..='Z' => Some(c as u8 - b'A' + 1),
                    '[' | '3' => Some(27),
                    '\\' | '4' => Some(28),
                    ']' | '5' => Some(29),
                    '^' | '6' => Some(30),
                    '_' | '7' | '/' => Some(31),
                    '?' | '8' => Some(127),
                    _ => None,
                }
            } else {
                None
            };
            match control {
                Some(b) => vec![b],
                None => c.to_string().into_bytes(),
            }
        }
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Backspace => vec![if ctrl { 0x08 } else { 0x7f }],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Esc => vec![0x1b],
        KeyCode::Up => { alt_prefix = false; csi_letter('A') }
        KeyCode::Down => { alt_prefix = false; csi_letter('B') }
        KeyCode::Right => { alt_prefix = false; csi_letter('C') }
        KeyCode::Left => { alt_prefix = false; csi_letter('D') }
        KeyCode::Home => { alt_prefix = false; csi_letter('H') }
        KeyCode::End => { alt_prefix = false; csi_letter('F') }
        KeyCode::Insert => { alt_prefix = false; csi_tilde(2) }
        KeyCode::Delete => { alt_prefix = false; csi_tilde(3) }
        KeyCode::PageUp => { alt_prefix = false; csi_tilde(5) }
        KeyCode::PageDown => { alt_prefix = false; csi_tilde(6) }
        KeyCode::F(n) => {
            alt_prefix = false;
            match n {
                1 => b"\x1bOP".to_vec(),
                2 => b"\x1bOQ".to_vec(),
                3 => b"\x1bOR".to_vec(),
                4 => b"\x1bOS".to_vec(),
                5 => csi_tilde(15),
                6 => csi_tilde(17),
                7 => csi_tilde(18),
                8 => csi_tilde(19),
                9 => csi_tilde(20),
                10 => csi_tilde(21),
                11 => csi_tilde(23),
                12 => csi_tilde(24),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    };

    if alt_prefix && !bytes.is_empty() {
        let mut out = vec![0x1b];
        out.extend(bytes);
        out
    } else {
        bytes
    }
}

/// A readable name for a key press, such as `Ctrl+C`, `Shift+Up` or `a`.
pub fn name(key: &KeyEvent) -> String {
    let mut out = String::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        out.push_str("Ctrl+");
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        out.push_str("Alt+");
    }
    // Shift is already in the character for printable keys.
    if key.modifiers.contains(KeyModifiers::SHIFT) && !matches!(key.code, KeyCode::Char(_)) {
        out.push_str("Shift+");
    }
    match key.code {
        KeyCode::Char(' ') => out.push_str("Space"),
        KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::CONTROL) => {
            out.push(c.to_ascii_uppercase())
        }
        KeyCode::Char(c) => out.push(c),
        KeyCode::F(n) => out.push_str(&format!("F{n}")),
        other => out.push_str(&format!("{other:?}")),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn plain_and_control_characters() {
        assert_eq!(encode(&key(KeyCode::Char('a'), KeyModifiers::NONE), false), b"a");
        assert_eq!(encode(&key(KeyCode::Char('c'), KeyModifiers::CONTROL), false), [3]);
        assert_eq!(encode(&key(KeyCode::Char('é'), KeyModifiers::NONE), false), "é".as_bytes());
        assert_eq!(encode(&key(KeyCode::Char('b'), KeyModifiers::ALT), false), b"\x1bb");
        assert_eq!(encode(&key(KeyCode::Enter, KeyModifiers::NONE), false), b"\r");
        assert_eq!(encode(&key(KeyCode::Backspace, KeyModifiers::NONE), false), [0x7f]);
    }

    #[test]
    fn arrows_follow_cursor_mode_and_modifiers() {
        assert_eq!(encode(&key(KeyCode::Up, KeyModifiers::NONE), false), b"\x1b[A");
        assert_eq!(encode(&key(KeyCode::Up, KeyModifiers::NONE), true), b"\x1bOA");
        assert_eq!(encode(&key(KeyCode::Right, KeyModifiers::CONTROL), true), b"\x1b[1;5C");
        assert_eq!(encode(&key(KeyCode::Delete, KeyModifiers::NONE), false), b"\x1b[3~");
        assert_eq!(encode(&key(KeyCode::F(5), KeyModifiers::NONE), false), b"\x1b[15~");
    }

    #[test]
    fn readable_names() {
        assert_eq!(name(&key(KeyCode::Char('a'), KeyModifiers::NONE)), "a");
        assert_eq!(name(&key(KeyCode::Char('A'), KeyModifiers::SHIFT)), "A");
        assert_eq!(name(&key(KeyCode::Char('c'), KeyModifiers::CONTROL)), "Ctrl+C");
        assert_eq!(name(&key(KeyCode::Char(' '), KeyModifiers::NONE)), "Space");
        assert_eq!(name(&key(KeyCode::Up, KeyModifiers::SHIFT)), "Shift+Up");
        assert_eq!(name(&key(KeyCode::Backspace, KeyModifiers::NONE)), "Backspace");
        assert_eq!(name(&key(KeyCode::F(12), KeyModifiers::NONE)), "F12");
        assert_eq!(name(&key(KeyCode::Char('x'), KeyModifiers::ALT)), "Alt+x");
    }
}
