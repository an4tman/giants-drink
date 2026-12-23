//! What the player's hands are doing: shell-integration marks from the prompt and a
//! per-command digest of timing and corrections, for Jane.
//!
//! The world's `.bashrc` adds OSC 133 marks: `A` where the prompt starts and `B` where it
//! ends (where typing begins), both in `PS1`; `C` from `PS0` when a command line has been
//! accepted and is about to run; `D;<status>` from `PROMPT_COMMAND` when it has finished.
//! The marks arrive through the `vt100` parser's callbacks, which see the raw byte stream (a
//! mark split across two reads is still one mark) and never draw them. Without the marks
//! everything here still works, minus exit statuses, command text and exact prompt knowledge.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A shell-integration mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    PromptStart,
    /// The prompt has been drawn; typing starts here. `scrolled` is how many rows the main
    /// screen had scrolled at the time, so the position can be followed as the screen moves.
    PromptEnd { row: u16, col: u16, scrolled: usize },
    /// A command line was accepted and is about to run; its text as echoed on the screen.
    CommandStart(Option<String>),
    /// Bash is about to draw a prompt; the last command's exit status.
    Finished(Option<i32>),
}

/// `vt100` callbacks that collect OSC 133 marks.
#[derive(Default)]
pub struct Marks {
    pub found: Vec<Mark>,
    /// Rows dropped off the top of the scrollback (the rest are counted by the screen).
    discarded: usize,
    prompt: Option<(u16, u16, usize)>,
}

impl Marks {
    /// How many rows the main screen has scrolled since the start.
    pub fn scrolled(&self, screen: &vt100::Screen) -> usize {
        self.discarded + screen.scrollback_len()
    }
}

/// Where a position recorded at `scrolled` is now, if still on screen.
pub fn follow(row: u16, at: usize, now: usize) -> Option<u16> {
    let moved = now.checked_sub(at)?;
    (row as usize).checked_sub(moved).map(|r| r as u16)
}

impl vt100::Callbacks for Marks {
    fn unhandled_osc(&mut self, screen: &mut vt100::Screen, params: &[&[u8]]) {
        let [b"133", kind, rest @ ..] = params else { return };
        let mark = match *kind {
            b"A" => Mark::PromptStart,
            b"B" => {
                let (row, col) = screen.cursor_position();
                let scrolled = self.scrolled(screen);
                self.prompt = Some((row, col, scrolled));
                Mark::PromptEnd { row, col, scrolled }
            }
            b"C" => {
                // The line has been echoed and the cursor sits below it.
                let text = self.prompt.take().and_then(|(row, col, at)| {
                    let row = follow(row, at, self.scrolled(screen))?;
                    let (cursor_row, _) = screen.cursor_position();
                    let end = cursor_row.checked_sub(1)?;
                    (end >= row).then(|| {
                        let (_, cols) = screen.size();
                        screen.contents_between(row, col, end, cols.get()).trim().to_string()
                    })
                });
                Mark::CommandStart(text)
            }
            b"D" => Mark::Finished(
                rest.first().and_then(|s| std::str::from_utf8(s).ok()).and_then(|s| s.parse().ok()),
            ),
            _ => return,
        };
        self.found.push(mark);
    }

    fn on_scroll(&mut self, _: vt100::capture::RowContents<'_>, alternate_screen: bool) {
        if !alternate_screen {
            self.discarded += 1;
        }
    }
}

/// How a key press counts in the digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Text,
    Erase,
    Tab,
    History,
    /// Ctrl-C or Ctrl-U: throws the line away.
    Abandon,
    Enter,
    Other,
}

pub fn classify(key: &KeyEvent) -> KeyKind {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Enter => KeyKind::Enter,
        KeyCode::Tab => KeyKind::Tab,
        KeyCode::Backspace | KeyCode::Delete => KeyKind::Erase,
        KeyCode::Up | KeyCode::Down => KeyKind::History,
        KeyCode::Char(c) if ctrl => match c.to_ascii_lowercase() {
            'c' | 'u' => KeyKind::Abandon,
            'h' | 'w' | 'd' | 'k' => KeyKind::Erase,
            'p' | 'n' | 'r' => KeyKind::History,
            'i' => KeyKind::Tab,
            'm' | 'j' => KeyKind::Enter,
            _ => KeyKind::Other,
        },
        KeyCode::Char('d') if alt => KeyKind::Erase,
        KeyCode::Char(_) if alt => KeyKind::Other,
        KeyCode::Char(_) => KeyKind::Text,
        _ => KeyKind::Other,
    }
}

/// Counters for the line being typed now.
#[derive(Clone, Debug, Default)]
struct Line {
    ready: Option<Instant>,
    first_key: Option<Instant>,
    erases: u32,
    tabs: u32,
    history: u32,
    /// Keys that put something on the line since it was last empty.
    typed: u32,
    suggested: bool,
}

#[derive(Clone, Debug)]
struct Command {
    text: Option<String>,
    entered: Instant,
    wait: Option<f64>,
    typing: Option<f64>,
    since_previous: Option<f64>,
    erases: u32,
    tabs: u32,
    history: u32,
    suggested: bool,
    /// `C` arrived: the shell accepted a non-empty line.
    started: bool,
    exit: Option<i32>,
    finished: Option<Instant>,
    reported: bool,
    reported_finish: bool,
}

/// Tracks keys and marks and writes the digest Jane receives with each observation.
pub struct Tracker {
    pub marks_seen: bool,
    /// Where typing starts on the current prompt line; `None` while a command runs.
    prompt: Option<(u16, u16, usize)>,
    line: Line,
    commands: Vec<Command>,
    previous_enter: Option<Instant>,
    /// The latest command is waiting for its `C` / `D` marks.
    awaiting: bool,
    abandoned: u32,
    empty_enters: u32,
    /// What the line held at the latest Enter, if it was a comment: one way of talking to Jane.
    comment: Option<String>,
    comments: Vec<String>,
}

fn secs(from: Instant, to: Instant) -> f64 {
    let d = to.saturating_duration_since(from).as_secs_f64();
    (d * 10.0).round() / 10.0
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}

impl Tracker {
    pub fn new() -> Self {
        Self {
            marks_seen: false,
            prompt: None,
            line: Line::default(),
            commands: Vec::new(),
            previous_enter: None,
            awaiting: false,
            abandoned: 0,
            empty_enters: 0,
            comment: None,
            comments: Vec::new(),
        }
    }

    /// Takes one mark. True when a command has just finished: the screen now holds something
    /// that Jane may not have been shown, even if no key was pressed for it.
    pub fn on_mark(&mut self, mark: Mark, now: Instant) -> bool {
        self.marks_seen = true;
        match mark {
            Mark::PromptStart => {}
            Mark::PromptEnd { row, col, scrolled } => {
                self.prompt = Some((row, col, scrolled));
                self.line.ready.get_or_insert(now);
            }
            Mark::CommandStart(text) => {
                self.prompt = None;
                if !self.awaiting {
                    // Typed ahead while the last command ran: no key was seen for it at a prompt.
                    self.commands.push(Command {
                        text,
                        entered: now,
                        wait: None,
                        typing: None,
                        since_previous: self.previous_enter.map(|previous| secs(previous, now)),
                        erases: 0,
                        tabs: 0,
                        history: 0,
                        suggested: false,
                        started: true,
                        exit: None,
                        finished: None,
                        reported: false,
                        reported_finish: false,
                    });
                    self.awaiting = true;
                } else {
                    if let Some(command) = self.commands.last_mut() {
                        command.started = true;
                        if text.is_some() {
                            command.text = text;
                        }
                    }
                }
            }
            Mark::Finished(status) => {
                if !self.awaiting {
                    return false; // A redrawn prompt (Ctrl-C, startup): not news.
                }
                self.awaiting = false;
                let Some(command) = self.commands.pop() else { return false };
                if command.started {
                    self.previous_enter = Some(command.entered);
                    self.commands.push(Command { exit: status, finished: Some(now), ..command });
                    return true;
                } else {
                    // Bash ran nothing: a comment or an empty line. Keep its corrections for the next.
                    match self.comment.take() {
                        Some(comment) => self.comments.push(comment),
                        None => self.empty_enters += 1,
                    }
                    self.line.erases += command.erases;
                    self.line.tabs += command.tabs;
                    self.line.history += command.history;
                }
            }
        }
        false
    }

    /// Without marks: the shell has gone quiet after an Enter, so assume a prompt.
    pub fn assume_prompt(&mut self, now: Instant) {
        if !self.marks_seen {
            self.line.ready.get_or_insert(now);
        }
    }

    /// Where typing starts on the screen now, if the shell has said so and no command runs.
    pub fn line_start(&self, scrolled_now: usize) -> Option<(u16, u16)> {
        let (row, col, at) = self.prompt?;
        Some((follow(row, at, scrolled_now)?, col))
    }

    /// The shell has marked a prompt that is waiting for input.
    pub fn at_marked_prompt(&self) -> bool {
        self.prompt.is_some()
    }

    /// What was on the line as Enter was pressed. Bash runs nothing for a comment, so without
    /// this one would look like an empty line.
    pub fn entered(&mut self, line: &str) {
        self.comment = line.trim().starts_with('#').then(|| line.trim().to_string());
    }

    /// The player has run something in this session.
    pub fn any_commands(&self) -> bool {
        !self.commands.is_empty()
    }

    /// How many of the player's last five commands failed. In the recorded runs three or more
    /// told the beginner from the capable player, whose experiments also fail but seldom in a
    /// row. A command stopped by a signal (Ctrl-C) has not failed; one with no known status
    /// (still running, or a shell without marks) does not count.
    pub fn recent_failures(&self) -> usize {
        let exits = self.commands.iter().rev().filter_map(|command| command.exit);
        exits.take(5).filter(|code| (1..=128).contains(code)).count()
    }

    /// Keys that put something on the line since it was last empty.
    pub fn typed(&self) -> u32 {
        self.line.typed
    }

    /// A suggestion was typed onto the line for the player.
    pub fn on_suggestion_typed(&mut self, now: Instant) {
        self.line.first_key.get_or_insert(now);
        self.line.suggested = true;
        self.line.typed += 1;
    }

    pub fn on_paste(&mut self, now: Instant) {
        self.line.first_key.get_or_insert(now);
        self.line.typed += 1;
    }

    /// A key reached the shell. `at_prompt` says whether a prompt was waiting for input and
    /// `line_empty` whether the screen showed nothing typed on it.
    pub fn on_key(&mut self, kind: KeyKind, at_prompt: bool, line_empty: bool, now: Instant) {
        if !at_prompt {
            return;
        }
        if !matches!(kind, KeyKind::Enter | KeyKind::Abandon) {
            self.line.first_key.get_or_insert(now);
        }
        match kind {
            KeyKind::Text => self.line.typed += 1,
            KeyKind::Erase => {
                self.line.erases += 1;
                self.line.typed = self.line.typed.saturating_sub(1);
            }
            KeyKind::Tab => self.line.tabs += 1,
            KeyKind::History => {
                self.line.history += 1;
                self.line.typed += 1;
            }
            KeyKind::Abandon => {
                // The screen can lag fast typing, so also trust the key count.
                if !line_empty || self.line.typed > 0 {
                    self.abandoned += 1;
                }
                // Timing starts again on the fresh line; the corrections still count.
                self.line.suggested = false;
                self.line.typed = 0;
                self.line.ready = Some(now);
                self.line.first_key = None;
            }
            KeyKind::Other => {}
            KeyKind::Enter => self.on_enter(line_empty, now),
        }
    }

    fn on_enter(&mut self, line_empty: bool, now: Instant) {
        let line = std::mem::take(&mut self.line);
        if !self.marks_seen && line_empty && line.typed == 0 {
            self.empty_enters += 1;
            return;
        }
        let command = Command {
            text: None,
            entered: now,
            wait: match (line.ready, line.first_key) {
                (Some(ready), Some(first)) => Some(secs(ready, first)),
                _ => None,
            },
            typing: line.first_key.map(|first| secs(first, now)),
            since_previous: self.previous_enter.map(|previous| secs(previous, now)),
            erases: line.erases,
            tabs: line.tabs,
            history: line.history,
            suggested: line.suggested,
            started: !self.marks_seen,
            exit: None,
            finished: None,
            reported: false,
            reported_finish: !self.marks_seen, // no marks: there will be no news
        };
        if self.marks_seen {
            self.awaiting = true;
        } else {
            self.previous_enter = Some(now);
        }
        self.commands.push(command);
        if self.commands.len() > 50 {
            self.commands.remove(0);
        }
    }

    /// Everything new since the last report, one line per item. Empty if nothing happened.
    pub fn report(&mut self, now: Instant) -> String {
        let mut lines = Vec::new();
        let pending = self.awaiting;
        let last = self.commands.len().saturating_sub(1);
        for (index, command) in self.commands.iter_mut().enumerate() {
            if pending && index == last && !command.started {
                continue; // Not known yet whether it was empty; report it next time.
            }
            let text = match &command.text {
                Some(text) => format!("`{text}`"),
                None => "a command".to_string(),
            };
            if command.reported {
                if !command.reported_finish {
                    if let Some(done) = command.finished {
                        command.reported_finish = true;
                        lines.push(format!(
                            "- earlier {text} finished: {} after {}s",
                            exit_text(command.exit),
                            secs(command.entered, done)
                        ));
                    }
                }
                continue;
            }
            command.reported = true;
            let mut parts = Vec::new();
            match command.finished {
                Some(done) => {
                    command.reported_finish = true;
                    let took = secs(command.entered, done);
                    if took >= 2.0 {
                        parts.push(format!("{} after {took}s", exit_text(command.exit)));
                    } else {
                        parts.push(exit_text(command.exit));
                    }
                }
                None if !command.reported_finish => {
                    parts.push(format!("still running ({}s)", secs(command.entered, now)))
                }
                None => {}
            }
            if let Some(s) = command.since_previous {
                parts.push(format!("{s}s since previous command"));
            }
            match (command.wait, command.typing) {
                (Some(w), Some(t)) => parts.push(format!("{w}s before first key, {t}s typing")),
                (None, Some(t)) => parts.push(format!("{t}s typing")),
                _ => {}
            }
            let mut counts = Vec::new();
            count(&mut counts, command.erases, "erase", "erases");
            count(&mut counts, command.tabs, "Tab", "Tabs");
            count(&mut counts, command.history, "history recall", "history recalls");
            if !counts.is_empty() {
                parts.push(counts.join(", "));
            } else if !command.suggested {
                parts.push("no corrections".into());
            }
            if command.suggested {
                parts.push("typed by your suggestion".into());
            }
            lines.push(format!("- {text}: {}", parts.join(" · ")));
        }
        match self.abandoned {
            0 => {}
            1 => lines.push("- 1 line abandoned with Ctrl-C/Ctrl-U".into()),
            n => lines.push(format!("- {n} lines abandoned with Ctrl-C/Ctrl-U")),
        }
        for comment in self.comments.drain(..) {
            lines.push(format!("- typed `{comment}`: a comment, so the shell ran nothing"));
        }
        match self.empty_enters {
            0 => {}
            1 => lines.push("- 1 Enter on an empty line".into()),
            n => lines.push(format!("- {n} Enters on an empty line")),
        }
        self.abandoned = 0;
        self.empty_enters = 0;
        lines.join("\n")
    }
}

fn count(parts: &mut Vec<String>, n: u32, one: &str, many: &str) {
    match n {
        0 => {}
        1 => parts.push(format!("1 {one}")),
        n => parts.push(format!("{n} {many}")),
    }
}

fn exit_text(exit: Option<i32>) -> String {
    match exit {
        Some(0) => "exit 0".into(),
        Some(code) => format!("exit {code} (failed)"),
        None => "exit unknown".into(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn feed(parser: &mut vt100::Parser<Marks>, chunks: &[&[u8]]) -> Vec<Mark> {
        for chunk in chunks {
            parser.process(chunk);
        }
        std::mem::take(&mut parser.callbacks_mut().found)
    }

    fn parser(rows: u16) -> vt100::Parser<Marks> {
        let n = |v| std::num::NonZeroU16::new(v).unwrap();
        vt100::Parser::new_with_callbacks(n(rows), n(40), 100, Marks::default())
    }

    const PROMPT: &[u8] = b"\x1b]133;A\x07player@outpost:~$ \x1b]133;B\x07";

    #[test]
    fn marks_are_found_even_when_split_and_never_drawn() {
        let mut p = parser(5);
        let marks = feed(
            &mut p,
            &[b"\x1b]133;D;1", b"27\x07\x1b]13", b"3;A\x07player@outpost:~$ \x1b]133;", b"B\x07"],
        );
        assert_eq!(
            marks,
            [
                Mark::Finished(Some(127)),
                Mark::PromptStart,
                Mark::PromptEnd { row: 0, col: 18, scrolled: 0 }
            ]
        );
        assert_eq!(p.screen().contents(), "player@outpost:~$ ");
        // Other OSCs and odd 133 forms are ignored.
        let marks = feed(&mut p, &[b"\x1b]133;D\x07\x1b]7;file://x\x07\x1b]133;Z\x07"]);
        assert_eq!(marks, [Mark::Finished(None)]);
    }

    #[test]
    fn command_text_is_read_when_it_starts_even_after_scrolling() {
        let mut p = parser(3);
        feed(&mut p, &[b"one\r\ntwo\r\n", PROMPT]);
        // A long command wraps, and the Enter scrolls the screen twice.
        let long = format!("echo {}", "x".repeat(30));
        let marks = feed(&mut p, &[long.as_bytes(), b"\r\n", b"\x1b]133;C\x07", b"xxx\r\n"]);
        assert_eq!(marks, [Mark::CommandStart(Some(long.clone()))]);
        assert_eq!(p.callbacks().scrolled(p.screen()), 3);
        // Enter on an empty line: bash sends no C at all; a C without a prompt has no text.
        let marks = feed(&mut p, &[b"\x1b]133;C\x07"]);
        assert_eq!(marks, [Mark::CommandStart(None)]);
        assert_eq!(follow(2, 1, 3), Some(0));
        assert_eq!(follow(1, 1, 3), None);
    }

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn classifies_keys() {
        assert_eq!(classify(&key(KeyCode::Char('a'), KeyModifiers::NONE)), KeyKind::Text);
        assert_eq!(classify(&key(KeyCode::Char('A'), KeyModifiers::SHIFT)), KeyKind::Text);
        assert_eq!(classify(&key(KeyCode::Backspace, KeyModifiers::NONE)), KeyKind::Erase);
        assert_eq!(classify(&key(KeyCode::Char('w'), KeyModifiers::CONTROL)), KeyKind::Erase);
        assert_eq!(classify(&key(KeyCode::Char('c'), KeyModifiers::CONTROL)), KeyKind::Abandon);
        assert_eq!(classify(&key(KeyCode::Char('u'), KeyModifiers::CONTROL)), KeyKind::Abandon);
        assert_eq!(classify(&key(KeyCode::Up, KeyModifiers::NONE)), KeyKind::History);
        assert_eq!(classify(&key(KeyCode::Tab, KeyModifiers::NONE)), KeyKind::Tab);
        assert_eq!(classify(&key(KeyCode::Enter, KeyModifiers::NONE)), KeyKind::Enter);
        assert_eq!(classify(&key(KeyCode::F(3), KeyModifiers::NONE)), KeyKind::Other);
    }

    fn prompt_at(tr: &mut Tracker, row: u16, t: Instant) {
        tr.on_mark(Mark::Finished(Some(0)), t);
        tr.on_mark(Mark::PromptEnd { row, col: 18, scrolled: 0 }, t);
    }

    #[test]
    fn digest_of_a_struggle() {
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);
        let mut tr = Tracker::new();
        prompt_at(&mut tr, 0, at(0.0));
        // Waits 4 s, types, erases twice, Tab, abandons with Ctrl-C.
        for (s, kind) in [(4.0, KeyKind::Text), (4.5, KeyKind::Text), (5.0, KeyKind::Erase), (5.2, KeyKind::Erase), (5.5, KeyKind::Tab)] {
            tr.on_key(kind, true, false, at(s));
        }
        tr.on_key(KeyKind::Abandon, true, false, at(6.0));
        tr.on_mark(Mark::Finished(Some(130)), at(6.0)); // bash redraws: not a command
        tr.on_mark(Mark::PromptEnd { row: 1, col: 18, scrolled: 0 }, at(6.0));
        tr.on_key(KeyKind::Text, true, true, at(7.0));
        tr.on_key(KeyKind::Enter, true, true, at(9.0));
        // Timing restarted at the Ctrl-C: 1 s to the first key, 2 s typing.
        assert!(!tr.at_marked_prompt() || tr.line_start(0).is_some());
        tr.on_mark(Mark::CommandStart(Some("cat nte.txt".into())), at(9.0));
        assert!(!tr.at_marked_prompt());
        tr.on_mark(Mark::Finished(Some(1)), at(9.1));
        tr.on_mark(Mark::PromptEnd { row: 3, col: 18, scrolled: 0 }, at(9.1));
        assert_eq!(tr.recent_failures(), 1);

        let report = tr.report(at(9.8));
        assert_eq!(
            report,
            "- `cat nte.txt`: exit 1 (failed) · 1s before first key, 2s typing · 2 erases, 1 Tab\n\
             - 1 line abandoned with Ctrl-C/Ctrl-U"
        );
        assert_eq!(tr.report(at(10.0)), "");

        // A long one, reported while it runs and again when it ends.
        tr.on_key(KeyKind::History, true, true, at(12.0));
        tr.on_key(KeyKind::Enter, true, false, at(12.5));
        tr.on_mark(Mark::CommandStart(Some("sleep 5".into())), at(12.5));
        assert_eq!(
            tr.report(at(13.2)),
            "- `sleep 5`: still running (0.7s) · 3.5s since previous command · 2.9s before first key, 0.5s typing · 1 history recall"
        );
        tr.on_mark(Mark::Finished(Some(0)), at(17.5));
        tr.on_mark(Mark::PromptEnd { row: 4, col: 18, scrolled: 0 }, at(17.5));
        // An empty Enter: no C, then D. Its corrections carry over to the next line.
        tr.on_key(KeyKind::Erase, true, true, at(17.8));
        tr.on_key(KeyKind::Enter, true, true, at(18.0));
        tr.on_mark(Mark::Finished(Some(0)), at(18.0));
        assert_eq!(tr.report(at(18.5)), "- earlier `sleep 5` finished: exit 0 after 5s\n- 1 Enter on an empty line");
        tr.on_mark(Mark::PromptEnd { row: 5, col: 18, scrolled: 0 }, at(18.0));
        tr.on_key(KeyKind::Text, true, true, at(19.0));
        tr.on_key(KeyKind::Enter, true, false, at(19.5));
        tr.on_mark(Mark::CommandStart(Some("ls".into())), at(19.5));
        tr.on_mark(Mark::Finished(Some(0)), at(19.6));
        assert_eq!(
            tr.report(at(20.0)),
            "- `ls`: exit 0 · 7s since previous command · 1s before first key, 0.5s typing · 1 erase"
        );
    }

    #[test]
    fn a_comment_is_passed_on_and_not_taken_for_an_empty_line() {
        let t0 = Instant::now();
        let mut tr = Tracker::new();
        prompt_at(&mut tr, 0, t0);
        for line in ["# are you there?", ""] {
            tr.on_key(KeyKind::Enter, true, line.is_empty(), t0);
            tr.entered(line);
            tr.on_mark(Mark::Finished(Some(0)), t0);
        }
        assert_eq!(tr.report(t0), "- typed `# are you there?`: a comment, so the shell ran nothing\n- 1 Enter on an empty line");
    }

    #[test]
    fn a_command_typed_ahead_is_reported_and_its_end_is_news() {
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);
        let mut tr = Tracker::new();
        prompt_at(&mut tr, 0, t0);
        tr.on_key(KeyKind::Text, true, true, t0);
        tr.on_key(KeyKind::Enter, true, false, t0);
        tr.on_mark(Mark::CommandStart(Some("sleep 9".into())), t0);
        tr.report(at(1.0));
        tr.on_key(KeyKind::Enter, false, false, at(5.0)); // Typed into the running program.
        assert!(tr.on_mark(Mark::Finished(Some(0)), at(9.0)));
        tr.on_mark(Mark::PromptEnd { row: 1, col: 18, scrolled: 0 }, at(9.0));
        tr.on_mark(Mark::CommandStart(Some("cat x".into())), at(9.0));
        assert!(tr.on_mark(Mark::Finished(Some(0)), at(9.0)));
        assert!(!tr.on_mark(Mark::Finished(Some(0)), at(9.5)), "a redrawn prompt");
        assert_eq!(tr.report(at(10.0)), "- earlier `sleep 9` finished: exit 0 after 9s\n- `cat x`: exit 0 · 9s since previous command · no corrections");
    }

    #[test]
    fn only_failures_among_the_last_five_commands_count() {
        let t0 = Instant::now();
        let mut tr = Tracker::new();
        prompt_at(&mut tr, 0, t0);
        let mut run = |exit| {
            tr.on_key(KeyKind::Text, true, false, t0);
            tr.on_key(KeyKind::Enter, true, false, t0);
            tr.on_mark(Mark::CommandStart(Some("x".into())), t0);
            tr.on_mark(Mark::Finished(Some(exit)), t0);
            tr.on_mark(Mark::PromptEnd { row: 0, col: 18, scrolled: 0 }, t0);
            tr.recent_failures()
        };
        // 130 is Ctrl-C: the player stopped it. The first failure drops out at the end.
        assert_eq!([127, 0, 1, 130, 2, 0].map(&mut run), [1, 1, 2, 2, 3, 2]);
        assert!(tr.any_commands() && !Tracker::new().any_commands());
    }

    #[test]
    fn a_command_not_yet_started_waits_for_the_next_report() {
        let t0 = Instant::now();
        let mut tr = Tracker::new();
        prompt_at(&mut tr, 0, t0);
        tr.on_key(KeyKind::Text, true, false, t0);
        tr.on_key(KeyKind::Enter, true, false, t0);
        assert_eq!(tr.report(t0), "");
        tr.on_mark(Mark::CommandStart(Some("ls".into())), t0);
        assert!(tr.report(t0).starts_with("- `ls`: still running"));
    }

    #[test]
    fn works_without_marks() {
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);
        let mut tr = Tracker::new();
        tr.assume_prompt(at(0.0));
        tr.on_key(KeyKind::Text, true, true, at(1.0));
        assert_eq!(tr.typed(), 1);
        tr.on_key(KeyKind::Enter, true, false, at(2.0));
        tr.on_key(KeyKind::Enter, true, true, at(3.0));
        assert_eq!(
            tr.report(at(3.0)),
            "- a command: 1s before first key, 1s typing · no corrections\n- 1 Enter on an empty line"
        );
        assert_eq!(tr.recent_failures(), 0);
    }

    #[test]
    fn keys_outside_a_prompt_do_not_count() {
        let t0 = Instant::now();
        let mut tr = Tracker::new();
        prompt_at(&mut tr, 0, t0);
        tr.on_key(KeyKind::Enter, true, false, t0);
        tr.on_mark(Mark::CommandStart(Some("vim".into())), t0);
        tr.on_key(KeyKind::Text, false, false, t0);
        tr.on_key(KeyKind::Enter, false, false, t0);
        assert_eq!(tr.report(t0).lines().count(), 1);
    }
}
