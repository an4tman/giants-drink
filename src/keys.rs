//! Turns key presses into the bytes a terminal would send to the shell, and decides which
//! paging keys and wheel notches scroll the game's own view of the output instead.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use vt100::{MouseProtocolEncoding, MouseProtocolMode};

/// Lines (or arrow keys) for one notch of the mouse wheel.
pub const WHEEL_LINES: usize = 3;

/// The parts of the inner terminal's state that decide where scrolling input goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modes {
    /// A full-screen program (`less`, `man`, `vim`) is up: there is no scrollback to show.
    pub alternate_screen: bool,
    pub app_cursor: bool,
    /// What mouse reporting the program has asked for, and how it wants it written.
    pub mouse: MouseProtocolMode,
    pub mouse_encoding: MouseProtocolEncoding,
}

impl Modes {
    pub fn of(screen: &vt100::Screen) -> Self {
        Self {
            alternate_screen: screen.alternate_screen(),
            app_cursor: screen.application_cursor(),
            mouse: screen.mouse_protocol_mode(),
            mouse_encoding: screen.mouse_protocol_encoding(),
        }
    }
}

/// Where a notch of the wheel goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wheel {
    /// Move the game's view of the scrollback by this many lines; positive is further back.
    View(isize),
    /// Send these bytes to the program instead; `note` says what they are, for the recording.
    Program { bytes: Vec<u8>, note: &'static str },
}

/// A paging key that moves the game's view of the scrollback instead of going to the shell:
/// by how many lines, positive being further back. `rows` is the height of the screen.
///
/// Plain PageUp and PageDown scroll by half a screen while the shell is on its normal screen
/// and belong to the program on the alternate screen. With Shift they always scroll. With
/// Ctrl or Alt they always go to the shell.
pub fn scroll_key(key: &KeyEvent, modes: Modes, rows: u16) -> Option<isize> {
    let page = (rows / 2).max(1) as isize;
    let by = match key.code {
        KeyCode::PageUp => page,
        KeyCode::PageDown => -page,
        _ => return None,
    };
    let scrolls = if key.modifiers.is_empty() { !modes.alternate_screen } else { key.modifiers == KeyModifiers::SHIFT };
    scrolls.then_some(by)
}

/// Where a mouse event goes, if it is a notch of the wheel (nothing else is acted on).
///
/// A program that has asked for mouse reports gets a real wheel report. Otherwise a program
/// on the alternate screen gets arrow keys, as terminals do for `less` and `man`, and on the
/// normal screen the wheel scrolls the game's view.
pub fn wheel(event: &MouseEvent, modes: Modes) -> Option<Wheel> {
    let up = match event.kind {
        MouseEventKind::ScrollUp => true,
        MouseEventKind::ScrollDown => false,
        _ => return None,
    };
    // X10 mode (`Press`) reports the three buttons only, never the wheel.
    let reports = matches!(modes.mouse, MouseProtocolMode::PressRelease | MouseProtocolMode::ButtonMotion | MouseProtocolMode::AnyMotion);
    Some(if reports {
        Wheel::Program { bytes: wheel_report(event, up, modes.mouse_encoding), note: "wheel report to the program" }
    } else if modes.alternate_screen {
        let arrow = KeyEvent::new(if up { KeyCode::Up } else { KeyCode::Down }, KeyModifiers::NONE);
        Wheel::Program { bytes: encode(&arrow, modes.app_cursor).repeat(WHEEL_LINES), note: "wheel as arrow keys" }
    } else {
        let lines = WHEEL_LINES as isize;
        Wheel::View(if up { lines } else { -lines })
    })
}

/// An xterm mouse report for one notch of the wheel at the event's cell.
fn wheel_report(event: &MouseEvent, up: bool, encoding: MouseProtocolEncoding) -> Vec<u8> {
    // Wheel up is button 64 and wheel down 65; Shift, Alt and Ctrl add 4, 8 and 16.
    let button = if up { 64 } else { 65 }
        + 4 * event.modifiers.contains(KeyModifiers::SHIFT) as u32
        + 8 * event.modifiers.contains(KeyModifiers::ALT) as u32
        + 16 * event.modifiers.contains(KeyModifiers::CONTROL) as u32;
    let (x, y) = (event.column as u32 + 1, event.row as u32 + 1);
    match encoding {
        MouseProtocolEncoding::Sgr => format!("\x1b[<{button};{x};{y}M").into_bytes(),
        // Each value is sent as 32 more than itself: in one byte, so cells past 223 cannot
        // be told apart...
        MouseProtocolEncoding::Default => {
            let byte = |value: u32| (value + 32).min(255) as u8;
            vec![0x1b, b'[', b'M', byte(button), byte(x), byte(y)]
        }
        // ...or as a UTF-8 character, which reaches cell 2015.
        MouseProtocolEncoding::Utf8 => {
            let mut out = String::from("\x1b[M");
            for value in [button, x, y] {
                out.push(char::from_u32((value + 32).min(0x7ff)).unwrap_or(' '));
            }
            out.into_bytes()
        }
    }
}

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
    let csi_tilde =
        |n: u8| -> Vec<u8> { if modifier > 1 { format!("\x1b[{n};{modifier}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() } };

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
        KeyCode::Up => {
            alt_prefix = false;
            csi_letter('A')
        }
        KeyCode::Down => {
            alt_prefix = false;
            csi_letter('B')
        }
        KeyCode::Right => {
            alt_prefix = false;
            csi_letter('C')
        }
        KeyCode::Left => {
            alt_prefix = false;
            csi_letter('D')
        }
        KeyCode::Home => {
            alt_prefix = false;
            csi_letter('H')
        }
        KeyCode::End => {
            alt_prefix = false;
            csi_letter('F')
        }
        KeyCode::Insert => {
            alt_prefix = false;
            csi_tilde(2)
        }
        KeyCode::Delete => {
            alt_prefix = false;
            csi_tilde(3)
        }
        KeyCode::PageUp => {
            alt_prefix = false;
            csi_tilde(5)
        }
        KeyCode::PageDown => {
            alt_prefix = false;
            csi_tilde(6)
        }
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
        KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::CONTROL) => out.push(c.to_ascii_uppercase()),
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

    const SHELL: Modes = Modes {
        alternate_screen: false,
        app_cursor: false,
        mouse: MouseProtocolMode::None,
        mouse_encoding: MouseProtocolEncoding::Default,
    };
    const PAGER: Modes = Modes { alternate_screen: true, ..SHELL };

    fn notch(kind: MouseEventKind) -> MouseEvent {
        MouseEvent { kind, column: 9, row: 4, modifiers: KeyModifiers::NONE }
    }

    #[test]
    fn page_keys_scroll_the_view_at_the_shell() {
        let (up, down) = (key(KeyCode::PageUp, KeyModifiers::NONE), key(KeyCode::PageDown, KeyModifiers::NONE));
        assert_eq!(scroll_key(&up, SHELL, 24), Some(12));
        assert_eq!(scroll_key(&down, SHELL, 24), Some(-12));
        assert_eq!(scroll_key(&up, SHELL, 25), Some(12));
        // A screen one row high still moves.
        assert_eq!(scroll_key(&up, SHELL, 1), Some(1));
        assert_eq!(scroll_key(&down, SHELL, 0), Some(-1));
    }

    #[test]
    fn page_keys_belong_to_a_full_screen_program() {
        assert_eq!(scroll_key(&key(KeyCode::PageUp, KeyModifiers::NONE), PAGER, 24), None);
        assert_eq!(scroll_key(&key(KeyCode::PageDown, KeyModifiers::NONE), PAGER, 24), None);
        // An application-cursor program on the normal screen does not change that.
        let readline = Modes { app_cursor: true, ..SHELL };
        assert_eq!(scroll_key(&key(KeyCode::PageUp, KeyModifiers::NONE), readline, 24), Some(12));
    }

    #[test]
    fn shift_page_keys_always_scroll_and_other_modifiers_never_do() {
        for modes in [SHELL, PAGER] {
            assert_eq!(scroll_key(&key(KeyCode::PageUp, KeyModifiers::SHIFT), modes, 24), Some(12));
            assert_eq!(scroll_key(&key(KeyCode::PageDown, KeyModifiers::SHIFT), modes, 24), Some(-12));
            for held in [KeyModifiers::CONTROL, KeyModifiers::ALT, KeyModifiers::CONTROL | KeyModifiers::SHIFT] {
                assert_eq!(scroll_key(&key(KeyCode::PageUp, held), modes, 24), None);
                assert_eq!(scroll_key(&key(KeyCode::PageDown, held), modes, 24), None);
            }
        }
    }

    #[test]
    fn no_other_key_scrolls() {
        for code in [KeyCode::Up, KeyCode::Down, KeyCode::Home, KeyCode::End, KeyCode::Char('k'), KeyCode::Enter] {
            for held in [KeyModifiers::NONE, KeyModifiers::SHIFT] {
                assert_eq!(scroll_key(&key(code, held), SHELL, 24), None, "{code:?}");
            }
        }
    }

    #[test]
    fn the_wheel_scrolls_the_view_at_the_shell() {
        assert_eq!(wheel(&notch(MouseEventKind::ScrollUp), SHELL), Some(Wheel::View(3)));
        assert_eq!(wheel(&notch(MouseEventKind::ScrollDown), SHELL), Some(Wheel::View(-3)));
        // Application-cursor mode alone (readline sets it while a line is edited) sends nothing.
        let readline = Modes { app_cursor: true, ..SHELL };
        assert_eq!(wheel(&notch(MouseEventKind::ScrollUp), readline), Some(Wheel::View(3)));
    }

    #[test]
    fn the_wheel_is_arrow_keys_to_a_full_screen_program() {
        let sent = |kind, modes| match wheel(&notch(kind), modes) {
            Some(Wheel::Program { bytes, note }) => (bytes, note),
            other => panic!("not sent to the program: {other:?}"),
        };
        assert_eq!(sent(MouseEventKind::ScrollUp, PAGER), (b"\x1b[A\x1b[A\x1b[A".to_vec(), "wheel as arrow keys"));
        assert_eq!(sent(MouseEventKind::ScrollDown, PAGER).0, b"\x1b[B\x1b[B\x1b[B");
        let app = Modes { app_cursor: true, ..PAGER };
        assert_eq!(sent(MouseEventKind::ScrollUp, app).0, b"\x1bOA\x1bOA\x1bOA");
        assert_eq!(sent(MouseEventKind::ScrollDown, app).0, b"\x1bOB\x1bOB\x1bOB");
        // X10 mouse mode never carries the wheel, so the program still gets arrows.
        let x10 = Modes { mouse: MouseProtocolMode::Press, ..PAGER };
        assert_eq!(sent(MouseEventKind::ScrollUp, x10).0, b"\x1b[A\x1b[A\x1b[A");
    }

    #[test]
    fn the_wheel_is_a_mouse_report_to_a_program_that_asked() {
        let report = |kind, modes| match wheel(&notch(kind), modes) {
            Some(Wheel::Program { bytes, note: "wheel report to the program" }) => bytes,
            other => panic!("not a report: {other:?}"),
        };
        for mode in [MouseProtocolMode::PressRelease, MouseProtocolMode::ButtonMotion, MouseProtocolMode::AnyMotion] {
            // On either screen: the cell is counted from one.
            for alternate_screen in [true, false] {
                let sgr = Modes { alternate_screen, mouse: mode, mouse_encoding: MouseProtocolEncoding::Sgr, ..SHELL };
                assert_eq!(report(MouseEventKind::ScrollUp, sgr), b"\x1b[<64;10;5M");
                assert_eq!(report(MouseEventKind::ScrollDown, sgr), b"\x1b[<65;10;5M");
            }
        }
        let plain = Modes { mouse: MouseProtocolMode::PressRelease, ..PAGER };
        assert_eq!(report(MouseEventKind::ScrollUp, plain), [0x1b, b'[', b'M', 96, 42, 37]);
        assert_eq!(report(MouseEventKind::ScrollDown, plain), [0x1b, b'[', b'M', 97, 42, 37]);
        let utf8 = Modes { mouse_encoding: MouseProtocolEncoding::Utf8, ..plain };
        assert_eq!(report(MouseEventKind::ScrollUp, utf8), [0x1b, b'[', b'M', 96, 42, 37]);
    }

    #[test]
    fn wheel_reports_carry_modifiers_and_far_cells() {
        let far = MouseEvent { kind: MouseEventKind::ScrollDown, column: 299, row: 0, modifiers: KeyModifiers::CONTROL };
        let modes = |mouse_encoding| Modes { mouse: MouseProtocolMode::AnyMotion, mouse_encoding, ..PAGER };
        let bytes = |encoding| match wheel(&far, modes(encoding)) {
            Some(Wheel::Program { bytes, .. }) => bytes,
            other => panic!("not sent: {other:?}"),
        };
        assert_eq!(bytes(MouseProtocolEncoding::Sgr), b"\x1b[<81;300;1M");
        // One byte cannot hold column 300; it stops at the last one it can.
        assert_eq!(bytes(MouseProtocolEncoding::Default), [0x1b, b'[', b'M', 113, 255, 33]);
        assert_eq!(bytes(MouseProtocolEncoding::Utf8), "\x1b[M\u{71}\u{14c}\u{21}".as_bytes());
    }

    #[test]
    fn only_the_wheel_is_acted_on() {
        use crossterm::event::MouseButton;
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
            MouseEventKind::Drag(MouseButton::Left),
            MouseEventKind::Moved,
            MouseEventKind::ScrollLeft,
            MouseEventKind::ScrollRight,
        ] {
            let reporting = Modes { mouse: MouseProtocolMode::AnyMotion, ..PAGER };
            for modes in [SHELL, PAGER, reporting] {
                assert_eq!(wheel(&notch(kind), modes), None, "{kind:?}");
            }
        }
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
