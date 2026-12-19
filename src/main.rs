//! Giant's Drink: a terminal with something living in it.

mod gallery;
mod jane;
mod keys;
mod record;
mod shell;
mod sprite;
mod sprites;
mod term;

use std::{
    num::NonZeroU16,
    time::{Duration, Instant},
};

use anyhow::Result;
use crossterm::{
    event::{
        DisableBracketedPaste, EnableBracketedPaste, Event, EventStream, KeyCode, KeyEventKind,
        KeyModifiers,
    },
    execute,
};
use futures_util::StreamExt;
use ratatui::layout::Rect;
use serde_json::json;
use tokio::sync::mpsc;

use crate::record::Recorder;

pub enum AppEvent {
    ShellOutput(Vec<u8>),
    ShellExited,
    JaneSay { text: String, mood: sprite::Mood },
    /// Jane has started (true) or finished (false) working out a reply.
    JaneThinking(bool),
}

fn nonzero(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n.max(1)).expect("at least one")
}

#[tokio::main]
async fn main() -> Result<()> {
    let image = std::env::var("GIANTS_DRINK_IMAGE").unwrap_or_else(|_| "giants-drink-world".into());
    let jane_enabled = std::env::var_os("GIANTS_DRINK_NO_JANE").is_none();
    let demo = std::env::var_os("GIANTS_DRINK_DEMO").is_some();

    if std::env::args().nth(1).as_deref() == Some("gallery") {
        sprites::load()?; // Report a broken sprite file before the screen is taken over.
        let mut terminal = ratatui::init();
        let result = gallery::run(&mut terminal).await;
        ratatui::restore();
        return result;
    }

    let (sprites, _) = sprites::load()?;
    let record = start_recording(&image, jane_enabled);
    let mut terminal = ratatui::init();
    execute!(std::io::stdout(), EnableBracketedPaste)?;
    let result = run(&mut terminal, &image, jane_enabled, demo, sprites, &record).await;
    let _ = execute!(std::io::stdout(), DisableBracketedPaste);
    ratatui::restore();

    let reason = match &result {
        Ok(End::Quit) => "quit (F12)".to_string(),
        Ok(End::ShellExited(_)) => "shell exited".to_string(),
        Err(error) => format!("error: {error:#}"),
    };
    if let Err(error) = &result {
        record.event("error", json!({ "message": format!("{error:#}") }));
    }
    record.finish(&reason);

    match result {
        Ok(End::ShellExited(Some(last_screen))) => {
            // The shell died straight away; show why (for example, the image is missing).
            eprintln!("{last_screen}");
            eprintln!("\nThe shell exited at once. Build the world first: docker build -t {image} world");
            std::process::exit(1);
        }
        Ok(_) => Ok(()),
        Err(error) => Err(error),
    }
}

/// How a run ended.
enum End {
    Quit,
    /// The shell exited; with its last screen if it died straight away.
    ShellExited(Option<String>),
}

/// Opens this run's recording folder, unless recording is off. Never stops the game.
fn start_recording(image: &str, jane_enabled: bool) -> Recorder {
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let unix = record::unix_now();
    let meta = record::Meta {
        start_time: record::local_time(unix).iso(),
        start_unix: unix,
        model: jane::model(),
        prompt_variant: jane::prompt_variant(),
        system_prompt: jane::system_prompt(),
        git_commit: record::GIT_COMMIT.to_string(),
        terminal: record::Size { cols, rows },
        image: image.to_string(),
        jane_enabled,
        version: env!("CARGO_PKG_VERSION").to_string(),
    };
    match Recorder::start(&meta) {
        Ok((recorder, _)) => recorder,
        Err(error) => {
            eprintln!("giants-drink: not recording this run: {error}");
            Recorder::disabled()
        }
    }
}

async fn run(
    terminal: &mut ratatui::DefaultTerminal,
    image: &str,
    jane_enabled: bool,
    demo: bool,
    sprites: sprites::SpriteSet,
    record: &Recorder,
) -> Result<End> {
    let size = terminal.size()?;
    let mut area = Rect::new(0, 0, size.width, size.height);

    let (app_tx, mut app_rx) = mpsc::unbounded_channel();
    let mut parser = vt100::Parser::new(nonzero(area.height), nonzero(area.width), 2000);
    let mut shell = shell::Shell::spawn(area.height, area.width, image, app_tx.clone())?;
    let started = Instant::now();

    let (observe_tx, observe_rx) = mpsc::unbounded_channel();
    if jane_enabled {
        tokio::spawn(jane::run(shell.container.clone(), observe_rx, app_tx.clone(), record.clone()));
    }

    let mut avatar = sprite::Avatar::new(sprites);
    if demo {
        avatar.say("this is only a test. carry on.", sprite::Mood::Amused, area);
    }

    // Jane is told about the screen once the shell has gone quiet after an Enter.
    let mut awaiting_quiet = Some(true); // Some(is_session_start)
    let mut last_activity = Instant::now();

    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            Some(Ok(event)) = events.next() => match event {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    if key.code == KeyCode::F(12) {
                        record.event("key", json!({ "name": "F12", "bytes": "", "note": "quit" }));
                        return Ok(End::Quit);
                    }
                    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                    let page = (area.height / 2).max(1) as usize;
                    match key.code {
                        KeyCode::PageUp if shift => {
                            record.event("key", json!({ "name": keys::name(&key), "bytes": "", "note": "scrollback" }));
                            let at = parser.screen().scrollback();
                            parser.screen_mut().set_scrollback(at + page);
                        }
                        KeyCode::PageDown if shift => {
                            record.event("key", json!({ "name": keys::name(&key), "bytes": "", "note": "scrollback" }));
                            let at = parser.screen().scrollback();
                            parser.screen_mut().set_scrollback(at.saturating_sub(page));
                        }
                        _ => {
                            parser.screen_mut().set_scrollback(0);
                            let bytes = keys::encode(&key, parser.screen().application_cursor());
                            record.event(
                                "key",
                                json!({ "name": keys::name(&key), "bytes": String::from_utf8_lossy(&bytes) }),
                            );
                            if !bytes.is_empty() {
                                shell.write(&bytes);
                            }
                            if key.code == KeyCode::Enter {
                                awaiting_quiet.get_or_insert(false);
                                last_activity = Instant::now();
                            }
                        }
                    }
                }
                Event::Paste(text) => {
                    record.event("paste", json!({ "text": text }));
                    if parser.screen().bracketed_paste() {
                        shell.write(format!("\x1b[200~{text}\x1b[201~").as_bytes());
                    } else {
                        shell.write(text.as_bytes());
                    }
                }
                Event::Resize(cols, rows) => {
                    record.resize(cols, rows);
                    area = Rect::new(0, 0, cols, rows);
                    parser.screen_mut().set_size(nonzero(rows), nonzero(cols));
                    shell.resize(rows, cols);
                }
                _ => {}
            },
            Some(event) = app_rx.recv() => match event {
                AppEvent::ShellOutput(bytes) => {
                    record.output(&bytes);
                    parser.process(&bytes);
                    last_activity = Instant::now();
                }
                AppEvent::ShellExited => {
                    let quick = started.elapsed() < Duration::from_secs(3);
                    return Ok(End::ShellExited(quick.then(|| parser.screen().contents())));
                }
                AppEvent::JaneSay { text, mood } => avatar.say(&text, mood, area),
                AppEvent::JaneThinking(thinking) => {
                    record.event("thinking", json!({ "on": thinking }));
                    avatar.set_thinking(thinking);
                }
            },
            _ = tick.tick() => {
                if let Some(session_start) = awaiting_quiet {
                    if last_activity.elapsed() > Duration::from_millis(700) {
                        awaiting_quiet = None;
                        // Her first sign of life: a flicker once the player has run something.
                        if !session_start && jane_enabled {
                            avatar.appear(area);
                        }
                        let _ = observe_tx.send(jane::Observation {
                            screen: parser.screen().contents().trim_end().to_string(),
                            session_start,
                            full_screen_program: parser.screen().alternate_screen(),
                        });
                    }
                }
                let (cursor_row, cursor_col) = parser.screen().cursor_position();
                let screen = parser.screen();
                let occupied = |column: u16, row: u16| {
                    screen.cell(row, column).is_some_and(|cell| cell.has_contents())
                };
                avatar.update(area, cursor_row, &occupied);
                terminal.draw(|frame| {
                    let screen = parser.screen();
                    term::draw(screen, frame.buffer_mut(), area);
                    avatar.render(frame.buffer_mut(), area);
                    if !screen.hide_cursor() && screen.scrollback() == 0 {
                        frame.set_cursor_position((cursor_col, cursor_row));
                    }
                })?;
            }
        }
    }
}
