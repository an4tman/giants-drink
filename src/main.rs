//! Giant's Drink: a terminal with something living in it.

mod digest;
mod gallery;
mod ghost;
mod jane;
mod keys;
mod loading;
mod local;
mod machine;
mod pace;
mod record;
mod select;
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
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
        EventStream, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind,
    },
    execute,
};
use futures_util::StreamExt;
use ratatui::layout::Rect;
use serde_json::json;
use tokio::sync::mpsc;

use crate::{machine::{Keeper, Machine, Trouble}, record::Recorder};

pub enum AppEvent {
    ShellOutput(Vec<u8>),
    ShellExited,
    JaneSay { text: String, mood: sprite::Mood },
    /// Jane has started (true) or finished (false) working out a reply.
    JaneThinking(bool),
    /// A call to the model failed; one plain line to show the player.
    JaneUnreachable(String),
    /// A challenge has ended with no other started since (true), or one has started (false).
    BetweenChallenges(bool),
    /// Jane has handed a design to the slower model (true) or has it back (false).
    JaneDeep(bool),
    /// Jane offers a command as ghost text; `reply` gets the tool result.
    Suggest {
        command: String,
        comment: String,
        mood: sprite::Mood,
        /// Shown because the player is new to the command line.
        teaching: bool,
        reply: tokio::sync::oneshot::Sender<String>,
    },
}

fn nonzero(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n.max(1)).expect("at least one")
}

/// Seconds from an environment variable, else the default.
fn env_seconds(name: &str, default: f64) -> Duration {
    let secs = std::env::var(name).ok().and_then(|v| v.trim().parse::<f64>().ok());
    Duration::from_secs_f64(secs.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(default))
}

/// What the app knows about the player's command line.
struct Prompt<'a> {
    screen: &'a vt100::Screen,
    tracker: &'a digest::Tracker,
    /// Where typing starts, if the shell has marked it and it is still on screen.
    start: Option<(u16, u16)>,
    /// The shell has gone quiet since the last Enter (the fallback without marks).
    quiet: bool,
}

impl<'a> Prompt<'a> {
    fn new(parser: &'a vt100::Parser<digest::Marks>, tracker: &'a digest::Tracker, quiet: bool) -> Self {
        let screen = parser.screen();
        let start = tracker.line_start(parser.callbacks().scrolled(screen));
        Self { screen, tracker, start, quiet }
    }

    /// A prompt is waiting for input, outside any full-screen program.
    fn ready(&self) -> bool {
        if self.screen.alternate_screen() || self.screen.scrollback() > 0 {
            return false;
        }
        if self.tracker.marks_seen { self.tracker.at_marked_prompt() } else { self.quiet }
    }

    /// What is typed after the prompt, when the shell has marked where typing starts.
    fn text(&self) -> Option<String> {
        let (row, col) = self.start?;
        let (cursor_row, _) = self.screen.cursor_position();
        let (_, cols) = self.screen.size();
        Some(self.screen.contents_between(row, col, cursor_row.max(row), cols.get()))
    }

    /// Nothing is typed on the line.
    fn empty(&self) -> bool {
        if self.tracker.at_marked_prompt() {
            self.start.is_some_and(|at| self.screen.cursor_position() == at)
                && self.text().is_some_and(|t| t.trim().is_empty())
        } else {
            self.tracker.typed() == 0
        }
    }

    /// What is typed, for a stall: `Some("")` when something is typed but unknown.
    fn partial(&self) -> Option<String> {
        if self.empty() {
            return None;
        }
        Some(self.text().map(|t| t.trim().to_string()).unwrap_or_default())
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let image = std::env::var("GIANTS_DRINK_IMAGE").unwrap_or_else(|_| "giants-drink-world".into());
    let jane_enabled = std::env::var_os("GIANTS_DRINK_NO_JANE").is_none();
    let demo = std::env::var_os("GIANTS_DRINK_DEMO").is_some();

    // Started by `claude` when the local test backend is in use: serve Jane's tools to it.
    if std::env::args().nth(1).as_deref() == Some("mcp-bridge") {
        let socket = std::env::args().nth(2).unwrap_or_default();
        return Ok(local::bridge(&socket, &jane::tool_specs())?);
    }
    // A look at what the models write, with no game around it: `try scene`, `try ahead`,
    // `try lines`. Scenes are not kept for a later run, but are remembered as used.
    if std::env::args().nth(1).as_deref() == Some("try") {
        let record = Recorder::disabled();
        let began = Instant::now();
        match std::env::args().nth(2).as_deref() {
            Some("lines") => match jane::loading_lines(&record).await {
                Some(lines) => lines.iter().for_each(|line| println!("{line}")),
                None => println!("no lines"),
            },
            Some(pace @ ("scene" | "ahead")) => {
                let pace = if pace == "ahead" { jane::Pace::Ahead } else { jane::Pace::Waiting };
                match jane::write_scene(&record, pace).await {
                    Some(scene) => {
                        println!("HOST {}\nLOGIN {}\nPREMISE {}\nNOTES {}", scene.hostname, scene.login, scene.premise, scene.notes);
                    }
                    None => println!("no scene"),
                }
            }
            Some("design") => {
                let player = std::env::args().nth(3).unwrap_or_default();
                let state = std::env::args().nth(4).unwrap_or_default();
                // The challenges so far, as a run's events.jsonl.
                let events = std::env::args().nth(5).map(std::fs::read_to_string).transpose()?.unwrap_or_default();
                println!("{}", jane::try_design(&player, &state, &events).await.unwrap_or_else(|error| error));
            }
            _ => println!("usage: giants-drink try scene|ahead|lines|design PLAYER STATE [EVENTS.jsonl]"),
        }
        println!("[{:.1}s]", began.elapsed().as_secs_f64());
        return Ok(());
    }
    // A look at the loading screen without waiting on a model: `b` marks the scene as written,
    // `r` starts again, any other key leaves.
    if std::env::args().nth(1).as_deref() == Some("loading") {
        let mut terminal = ratatui::init();
        let result = preview_loading(&mut terminal).await;
        ratatui::restore();
        return result;
    }
    if std::env::args().nth(1).as_deref() == Some("gallery") {
        sprites::load()?; // Report a broken sprite file before the screen is taken over.
        let mut terminal = ratatui::init();
        let result = gallery::run(&mut terminal).await;
        ratatui::restore();
        return result;
    }

    let (sprites, _) = sprites::load()?;
    // The machine is kept from one play to the next when Jane is there to keep it going.
    let mut plan = Plan { image, jane_enabled, demo, keeper: None, fresh: std::env::args().nth(1).as_deref() == Some("new"), word: None };
    let keeps = jane_enabled && !demo && !stock_scene();
    if keeps {
        let (opened, problem) = Keeper::open(&record::runs_dir())?;
        plan.word = problem;
        match opened {
            machine::Opened::Mine(keeper) => plan.keeper = Some(keeper),
            machine::Opened::Taken if plan.fresh => anyhow::bail!("another game is using the machine; leave that one first"),
            machine::Opened::Taken => {
                plan.word = Some("Another game is using your machine. This one is thrown away when you leave.".into());
            }
        }
    } else if plan.fresh {
        anyhow::bail!("only the machine of a full game is kept, not of one without the model or on the stock scene, so there is none to replace");
    }
    if plan.fresh && plan.keeper.as_ref().and_then(Keeper::machine).is_some_and(|machine| machine.built) && !agreed_to_lose_it()? {
        println!("Your machine is as you left it.");
        return Ok(());
    }
    let image = plan.image.clone();
    let record = start_recording(&image, jane_enabled);
    let mut terminal = ratatui::init();
    let result = match capture_input() {
        Ok(()) => run(&mut terminal, plan, sprites, &record).await,
        Err(error) => Err(error.into()),
    };
    release_input();
    ratatui::restore();

    let reason = match &result {
        Ok(End::Quit) => "quit (F12)".to_string(),
        Ok(End::Closed) => "the terminal was closed".to_string(),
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
            eprintln!("{}", last_screen.text);
            if last_screen.kept {
                eprintln!("\nThe shell exited at once. If it does so every time, `giants-drink new` starts another machine.");
                std::process::exit(1);
            }
            eprintln!("\nThe shell exited at once. Build the world first: docker build -t {image} world && docker build --target blank -t {image}:blank world");
            std::process::exit(1);
        }
        Ok(_) => Ok(()),
        Err(error) => Err(error),
    }
}

/// What is to be played, settled before the screen is taken over.
struct Plan {
    image: String,
    jane_enabled: bool,
    demo: bool,
    /// The kept machine, if this game has it.
    keeper: Option<Keeper>,
    /// A new machine was asked for.
    fresh: bool,
    /// Something the player should know about their machine.
    word: Option<String>,
}

fn stock_scene() -> bool {
    std::env::var("GIANTS_DRINK_SCENE").as_deref() == Ok("stock")
}

/// Asks before the player's machine, and all they made in it, is removed.
fn agreed_to_lose_it() -> std::io::Result<bool> {
    print!("This removes your machine and everything on it. Start a new one? [y/N] ");
    std::io::Write::flush(&mut std::io::stdout())?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// The player's terminal has been closed, or the game told to stop. Without this the game would
/// die where it stands, with the machine running and Jane's last turn unsaved.
struct Closing {
    hangup: tokio::signal::unix::Signal,
    terminate: tokio::signal::unix::Signal,
}

impl Closing {
    fn listen() -> std::io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self { hangup: signal(SignalKind::hangup())?, terminate: signal(SignalKind::terminate())? })
    }

    async fn told(&mut self) {
        tokio::select! {
            _ = self.hangup.recv() => {}
            _ = self.terminate.recv() => {}
        }
    }
}

/// Takes the mouse (for the wheel) and bracketed paste from the player's terminal. A panic
/// gives them back too, before `ratatui::init`'s hook restores the screen and the message
/// prints; so this goes after `ratatui::init`.
fn capture_input() -> std::io::Result<()> {
    let restore = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        release_input();
        restore(info);
    }));
    execute!(std::io::stdout(), EnableBracketedPaste, EnableMouseCapture)
}

/// Gives the mouse and bracketed paste back. Harmless when they were never taken, or twice.
fn release_input() {
    let _ = execute!(std::io::stdout(), DisableMouseCapture, DisableBracketedPaste);
}

/// Moves the view of the scrollback by `by` lines, positive being further back. The emulator
/// keeps it between the bottom and the oldest line it still has.
fn scroll_view(parser: &mut vt100::Parser<digest::Marks>, by: isize) {
    let at = parser.screen().scrollback();
    parser.screen_mut().set_scrollback(at.saturating_add_signed(by));
}

/// Sends Jane what the screen shows now, with the digest, and records it.
fn observe(
    tx: &mpsc::UnboundedSender<jane::Observation>,
    record: &Recorder,
    screen: &vt100::Screen,
    tracker: &mut digest::Tracker,
    trigger: jane::Trigger,
    suggestion: Option<String>,
) {
    let observation = jane::Observation {
        screen: screen.contents().trim_end().to_string(),
        full_screen_program: screen.alternate_screen(),
        digest: tracker.report(Instant::now()),
        failures: tracker.recent_failures(),
        trigger,
        suggestion,
    };
    record.event(
        "observation",
        json!({
            "trigger": observation.trigger.name(),
            "detail": format!("{:?}", observation.trigger),
            "full_screen_program": observation.full_screen_program,
            "digest": observation.digest,
            "recent_failures": observation.failures,
            "suggestion": observation.suggestion,
            "screen": observation.screen,
        }),
    );
    let _ = tx.send(observation);
}

/// News of Jane's suggestions for her next look: what became of the last one, and whether
/// one is still waiting.
fn suggestion_report(news: &mut Option<String>, current: Option<&ghost::Ghost>) -> Option<String> {
    let waiting = current.map(|offer| {
        if offer.visible {
            format!("`{}` is still showing on their line; they have not touched it.", offer.command)
        } else {
            format!("`{}` is waiting for their command line to be empty.", offer.command)
        }
    });
    match (news.take(), waiting) {
        (Some(news), Some(waiting)) => Some(format!("{news} {waiting}")),
        (news, waiting) => news.or(waiting),
    }
}

/// How a run ended.
enum End {
    Quit,
    /// From outside: see `Closing`.
    Closed,
    /// The shell exited; with its last screen if it died straight away.
    ShellExited(Option<LastScreen>),
}

struct LastScreen {
    text: String,
    kept: bool,
}

async fn preview_loading(terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    let mut keys = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(66));
    let (mut began, mut building, mut seed) = (Instant::now(), None, std::process::id() as u64);
    let stock = loading::stock_lines();
    loop {
        tokio::select! {
            Some(Ok(event)) = keys.next() => {
                let Event::Key(key) = event else { continue };
                if key.kind == KeyEventKind::Release {
                    continue;
                }
                match key.code {
                    KeyCode::Char('b') => building = Some(began.elapsed()),
                    KeyCode::Char('r') => (began, building, seed) = (Instant::now(), None, seed + 1),
                    _ => return Ok(()),
                }
            }
            _ = tick.tick() => {
                terminal.draw(|frame| {
                    let area = frame.area();
                    let source = Some(loading::Lines { starts: loading::LOG_STARTS, lines: &stock });
                    loading::draw(frame.buffer_mut(), area, began.elapsed(), seed, building, source);
                })?;
            }
        }
    }
}

/// The loading screen's state across the two waits it covers (the scene being written, then
/// built): when it came up, and the lines of its log once they are chosen.
struct Loading {
    began: Instant,
    closing: Closing,
    /// Lines being written for this run by the small model, until they arrive or are given up on.
    writing: Option<tokio::task::JoinHandle<Option<Vec<String>>>>,
    /// When the log starts (milliseconds since `began`) and what it says.
    lines: Option<(u64, Vec<String>)>,
}

impl Loading {
    /// Settles the log's lines: the fresh ones if they have come, the screen's own if the
    /// wait for them has run out.
    fn settle(&mut self, fresh: Option<Vec<String>>) {
        let now = self.began.elapsed().as_millis() as u64;
        let lines = fresh.unwrap_or_else(loading::stock_lines);
        self.lines = Some((now.max(loading::LOG_STARTS), lines));
        self.writing = None;
    }
}

/// Runs `work` while the loading screen plays. `None` if the player quit (F12 or Ctrl-C) or was
/// cut off before it finished.
async fn connecting_while<T>(
    terminal: &mut ratatui::DefaultTerminal,
    state: &mut Loading,
    building: Option<Duration>,
    work: impl std::future::Future<Output = T>,
) -> Result<Option<T>> {
    tokio::pin!(work);
    let seed = std::process::id() as u64;
    let mut keys = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(66));
    loop {
        tokio::select! {
            done = &mut work => return Ok(Some(done)),
            () = state.closing.told() => return Ok(None),
            fresh = async { state.writing.as_mut().expect("checked").await }, if state.writing.is_some() => {
                state.settle(fresh.ok().flatten());
            }
            Some(Ok(event)) = keys.next() => {
                if let Event::Key(key) = event {
                    let ctrl_c = key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
                    if key.kind != KeyEventKind::Release && (key.code == KeyCode::F(12) || ctrl_c) {
                        return Ok(None);
                    }
                }
            }
            _ = tick.tick() => {
                // Fresh lines that are not here in time are done without.
                if state.lines.is_none() && state.began.elapsed().as_millis() as u64 >= loading::LINES_WAIT {
                    if let Some(late) = state.writing.take() {
                        late.abort();
                    }
                    state.settle(None);
                }
                let source = state.lines.as_ref().map(|(starts, lines)| loading::Lines { starts: *starts, lines });
                let elapsed = state.began.elapsed();
                terminal.draw(|frame| {
                    let area = frame.area();
                    loading::draw(frame.buffer_mut(), area, elapsed, seed, building, source);
                })?;
            }
        }
    }
}

/// Sends the selected text to the host terminal's clipboard and primary selection.
fn copy_selection(
    selection: Option<&select::Selection>,
    shown: &ratatui::buffer::Buffer,
    screen: &vt100::Screen,
    record: &Recorder,
) {
    use std::io::Write;
    let text = selection.map(|chosen| chosen.text(shown, |row| screen.row_wrapped(row)));
    let Some(text) = text.filter(|text| !text.trim().is_empty()) else { return };
    record.event("copy", json!({ "text": text }));
    let mut out = std::io::stdout();
    let _ = out.write_all(select::copy_sequence(&text).as_bytes());
    let _ = out.flush();
}

/// Opens this run's recording folder, unless recording is off. Never stops the game.
fn start_recording(image: &str, jane_enabled: bool) -> Recorder {
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let unix = record::unix_now();
    let meta = record::Meta {
        start_time: record::local_time(unix).iso(),
        start_unix: unix,
        model: jane::model(),
        prompt_variant: jane::prompt_variant().to_string(),
        system_prompt: jane::system_prompt(None, false),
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

/// The kept machine, started and in the state it will be in when its shell is let go.
struct Woken {
    shell: shell::Shell,
    machine: Machine,
    account: String,
    /// Something that ran before does not run now, so Jane goes first.
    wait: bool,
}

/// Starts the kept machine. What it cannot do is told in the error.
async fn wake(keeper: &Keeper, machine: Machine, area: Rect, output: mpsc::Sender<AppEvent>, record: &Recorder) -> Result<Woken, Trouble> {
    let mut machine = machine;
    let seen = machine::start(&machine).await?;
    // From here on, whatever happens, dropping `shell` switches the machine off again.
    let shell = shell::Shell::kept_machine(area, &machine.container, output).map_err(|error| Trouble::NoDocker(format!("{error:#}")))?;
    // A machine that was still running after a crash shows better than the last note what was
    // on it, unless that crash was in the middle of the last awakening.
    if seen.is_some() && !machine.waking {
        machine.running = seen;
    }
    let booted = machine::boot(&machine.container).await;
    let now = machine::running(&machine.container).await.unwrap_or_default();
    let wait = machine.running.iter().flat_map(|before| machine::lost(before, &now)).any(|process| !process.terminal);
    let account = machine::account(&machine, booted.as_deref(), &now, wait);
    record.event("machine", json!({ "kind": "resumed", "container": machine.container, "left": machine.left, "cut_off": machine.open, "boot": booted, "before": machine.running, "now": now }));
    let running = machine.running.clone();
    let saved = keeper.save(|kept| {
        kept.open = true;
        kept.waking = true;
        kept.running = running;
    });
    if let Err(error) = saved {
        record.event("error", json!({ "message": format!("the machine's file could not be saved: {error}") }));
    }
    Ok(Woken { shell, machine, account, wait })
}

/// The longest Jane may hold the player up after a start. The machine itself lets the shell go
/// after two minutes, so this has to be well under that.
const AWAKENING: Duration = Duration::from_secs(60);

async fn run(terminal: &mut ratatui::DefaultTerminal, plan: Plan, sprites: sprites::SpriteSet, record: &Recorder) -> Result<End> {
    let Plan { image, jane_enabled, demo, mut keeper, fresh, mut word } = plan;
    let size = terminal.size()?;
    let mut area = Rect::new(0, 0, size.width, size.height);

    let (app_tx, mut app_rx) = mpsc::unbounded_channel();
    // The shell's output waits in a short queue. When it is full the shell waits too, as it would
    // at a slow terminal: with no limit, `yes` got far ahead of the screen and Ctrl-C seemed dead.
    let (shell_tx, mut shell_rx) = mpsc::channel(16);
    let mut parser = vt100::Parser::new_with_callbacks(
        nonzero(area.height),
        nonzero(area.width),
        2000,
        digest::Marks::default(),
    );
    let mut tracker = digest::Tracker::new();
    let mut state = Loading { began: Instant::now(), closing: Closing::listen()?, writing: None, lines: None };

    // The machine of the last visit, if there is one and it comes up.
    let mut woken = None;
    let last = keeper.as_ref().and_then(Keeper::machine).filter(|machine| machine.built && !fresh);
    if let (Some(keeper), Some(machine)) = (&keeper, last) {
        state.lines = Some((loading::LOG_STARTS, loading::WAKING.map(str::to_string).to_vec()));
        let container = machine.container.clone();
        let outcome = connecting_while(terminal, &mut state, None, wake(keeper, machine, area, shell_tx.clone(), record)).await?;
        match outcome {
            None => {
                // Perhaps in the middle of being started, when nothing else would stop it.
                machine::stop(&container, false);
                return Ok(End::Quit);
            }
            Some(Ok(up)) => woken = Some(up),
            Some(Err(Trouble::NoDocker(why))) => anyhow::bail!("{why}"),
            Some(Err(Trouble::Gone)) => {
                record.event("machine", json!({ "kind": "gone", "container": container }));
                word = Some("Your machine is gone: its container was removed. This is a new one.".into());
            }
            Some(Err(Trouble::WillNotStart(why))) => {
                record.event("machine", json!({ "kind": "will not start", "container": container, "why": why }));
                keeper.put_aside();
                word = Some(format!("Your machine would not start; it is still there, as container {container}. This is a new one."));
            }
        }
    }

    let blank = std::env::var("GIANTS_DRINK_BLANK_IMAGE").unwrap_or_else(|_| format!("{image}:blank"));
    let (scene, back, mut shell) = match woken {
        Some(Woken { mut shell, machine, account, wait }) => {
            tokio::spawn(jane::prepare_next(record.clone(), blank));
            jane::recall_scene(&machine.scene);
            let (ready, done) = tokio::sync::oneshot::channel();
            let back = jane::Back { account, ready: wait.then_some(ready) };
            if !wait {
                machine::release(&shell.container).await;
                shell.released = true;
            }
            (Some(machine.scene), Some((back, done)), shell)
        }
        None => {
            // With Jane awake, the scene is written fresh for each run and built into a blank machine
            // before the player's shell starts. The wait is dressed as a connection being made.
            // A scene written ahead by an earlier run is used at once; otherwise one is written now.
            state.lines = None;
            state.began = Instant::now();
            let mut scene = if jane_enabled {
                match jane::take_scene(record) {
                    Some(scene) => Some(scene),
                    None => {
                        // The small model writes this wait's log lines while the scene is written.
                        let for_lines = record.clone();
                        state.writing = Some(tokio::spawn(async move { jane::loading_lines(&for_lines).await }));
                        match connecting_while(terminal, &mut state, None, jane::write_scene(record, jane::Pace::Waiting)).await? {
                            Some(scene) => scene,
                            None => return Ok(End::Quit),
                        }
                    }
                }
            } else {
                None
            };
            if jane_enabled && !stock_scene() {
                // And one is written in the background for a later run.
                tokio::spawn(jane::prepare_next(record.clone(), blank.clone()));
            }
            // Only a written scene is kept. What was kept before stays until its place is taken.
            if scene.is_none() && keeper.take().is_some() && fresh {
                word = Some("No new machine could be made. This one is thrown away when you leave; yours is as you left it.".into());
            }
            let mut shell = match &scene {
                Some(written) => {
                    let named = match &keeper {
                        Some(keeper) => {
                            let machine = Machine::new(written.clone());
                            let name = machine.container.clone();
                            keeper.replace(machine)?;
                            Some(name)
                        }
                        None => None,
                    };
                    shell::Shell::new_machine(area, &blank, &written.hostname, true, named.as_deref(), shell_tx)?
                }
                None => shell::Shell::new_machine(area, &image, "outpost", false, None, shell_tx)?,
            };
            record.event("machine", json!({ "kind": if keeper.is_some() { "new" } else { "throwaway" }, "container": shell.container }));
            if let Some(written) = scene.as_mut() {
                let container = shell.container.clone();
                let building = Some(state.began.elapsed());
                let built = connecting_while(terminal, &mut state, building, async {
                    // Give docker a moment to have the container up before the first exec.
                    tokio::time::sleep(Duration::from_millis(700)).await;
                    jane::build_scene(&container, written, record).await;
                    machine::release(&container).await;
                })
                .await?;
                if built.is_none() {
                    return Ok(End::Quit);
                }
                shell.released = true;
                if let Some(keeper) = &keeper {
                    shell.kept = true;
                    keeper.save(|machine| {
                        machine.built = true;
                        machine.scene = written.clone();
                    })?;
                }
            }
            (scene, None, shell)
        }
    };

    let (observe_tx, observe_rx) = mpsc::unbounded_channel();
    let (stop_jane, stop) = tokio::sync::oneshot::channel();
    let (back, ready) = back.unzip();
    let jane = jane_enabled.then(|| {
        let start = jane::Start { container: shell.container.clone(), scene, keeper: keeper.clone(), back, stop };
        tokio::spawn(jane::run(start, observe_rx, app_tx.clone(), record.clone()))
    });
    if let Some(ready) = ready.filter(|_| !shell.released) {
        let container = shell.container.clone();
        let waited = connecting_while(terminal, &mut state, None, async {
            let _ = tokio::time::timeout(AWAKENING, ready).await;
            machine::release(&container).await;
        })
        .await?;
        if waited.is_none() {
            leave(jane, stop_jane, keeper, &shell, 0).await;
            return Ok(End::Quit);
        }
        shell.released = true;
    }
    let started = Instant::now();
    let mut closing = state.closing;

    let mut avatar = sprite::Avatar::new(sprites);
    // Text picked out with the mouse, and the count of quick clicks that picks words and lines.
    let mut selection: Option<select::Selection> = None;
    let mut clicks = select::Clicks::default();
    let mut shown = ratatui::buffer::Buffer::empty(area);
    // A line from the game itself, not from Jane, and when it was raised.
    let mut notice: Option<(String, Instant)> = word.map(|word| (word, Instant::now()));
    if let Some((line, _)) = &notice {
        record.event("notice", json!({ "text": line }));
    }
    if let Some(said) = keeper.as_ref().and_then(Keeper::machine).map(|machine| machine.said).filter(|said| *said > 0) {
        avatar.come_back(said, area);
    }
    if demo {
        avatar.say("this is only a test. carry on.", sprite::Mood::Amused, area);
        // And a canned suggestion, held until the first prompt is empty.
        let (reply, _) = tokio::sync::oneshot::channel();
        let _ = app_tx.send(AppEvent::Suggest {
            command: "ls -a".into(),
            comment: "`ls -a` lists the hidden files too. Tab to take it.".into(),
            mood: sprite::Mood::Smug,
            teaching: false,
            reply,
        });
    }

    // Jane is told about the screen once the shell has gone quiet after an Enter.
    let mut awaiting_quiet = Some(true); // Some(is_session_start)
    let mut last_activity = Instant::now();
    // Output that never pauses (`yes`, a loop) would otherwise keep her blind for as long as it
    // runs: she gets one look in the middle of it, and the usual one when it stops.
    let mut waiting_since = Instant::now();
    let mut looked_midway = false;
    // The look she is waiting for was brought on by a command ending and not by a key.
    let mut by_itself = false;

    // Jane is also woken when the player sits idle, at a prompt or in front of a running
    // program: how soon is in `pace.rs`. Any key starts the count again.
    let patience = pace::Patience {
        short: env_seconds("GIANTS_DRINK_STALL_SHORT", 25.0),
        long: env_seconds("GIANTS_DRINK_STALL_LONG", 120.0),
    };
    let mut last_input = Instant::now();
    let mut last_output = Instant::now();
    let mut last_said = Instant::now();
    let mut last_look = Instant::now();
    let mut quiet_looks = 0;
    // What Jane's side of the game knows of the player, for how long to leave them.
    let mut between = false;
    let mut taught = false;

    // Jane's suggestion on the command line, and news of the last one for her next look.
    let mut suggestion: Option<ghost::Ghost> = None;
    let mut suggestion_news: Option<String> = None;

    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let end = loop {
        tokio::select! {
            () = closing.told() => break Ok(End::Closed),
            Some(Ok(event)) = events.next() => match event {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    if key.code == KeyCode::F(12) {
                        record.event("key", json!({ "name": "F12", "bytes": "", "note": "quit" }));
                        break Ok(End::Quit);
                    }
                    selection = None;
                    // Paging through the scrollback is reading, not typing: it reaches neither
                    // the shell nor the digest, leaves a suggestion where it is and does not
                    // put off a stall.
                    if let Some(by) = keys::scroll_key(&key, keys::Modes::of(parser.screen()), area.height) {
                        record.event("key", json!({ "name": keys::name(&key), "bytes": "", "note": "scrollback" }));
                        scroll_view(&mut parser, by);
                        continue;
                    }
                    last_input = Instant::now();
                    quiet_looks = 0;
                    // A suggestion on the line: Tab takes it; any other key sends it away.
                    if let Some(offer) = suggestion.take() {
                        if offer.visible && key.code == KeyCode::Tab && key.modifiers.is_empty() {
                            record.event(
                                "key",
                                json!({ "name": "Tab", "bytes": offer.command, "note": "accepted suggestion" }),
                            );
                            record.event("suggestion", json!({ "action": "accepted", "command": offer.command }));
                            shell.write(offer.command.as_bytes());
                            tracker.on_suggestion_typed(Instant::now());
                            suggestion_news = Some(format!(
                                "`{}` was accepted: Tab typed it onto their line. It has not run until they press Enter.",
                                offer.command
                            ));
                            continue;
                        } else if offer.visible {
                            record.event(
                                "suggestion",
                                json!({ "action": "dismissed", "command": offer.command, "key": keys::name(&key) }),
                            );
                            suggestion_news = Some(format!(
                                "`{}` was dismissed: they pressed {} instead of Tab.",
                                offer.command,
                                keys::name(&key)
                            ));
                        } else if key.code == KeyCode::Enter {
                            record.event("suggestion", json!({ "action": "dropped", "command": offer.command }));
                            suggestion_news = Some(format!(
                                "`{}` never showed: they ran their own line first, so it was dropped.",
                                offer.command
                            ));
                        } else {
                            suggestion = Some(offer); // still waiting for an empty line
                        }
                    }
                    // Any key for the shell brings the view back to the bottom.
                    parser.screen_mut().set_scrollback(0);
                    let bytes = keys::encode(&key, parser.screen().application_cursor());
                    record.event(
                        "key",
                        json!({ "name": keys::name(&key), "bytes": String::from_utf8_lossy(&bytes) }),
                    );
                    let kind = digest::classify(&key);
                    let line = Prompt::new(&parser, &tracker, awaiting_quiet.is_none());
                    let (ready, empty) = (line.ready(), line.empty());
                    let text = line.text().unwrap_or_default();
                    tracker.on_key(kind, ready, empty, Instant::now());
                    if key.code == KeyCode::Enter {
                        tracker.entered(&text);
                    }
                    if !bytes.is_empty() {
                        shell.write(&bytes);
                    }
                    if key.code == KeyCode::Enter {
                        if awaiting_quiet.is_none() {
                            awaiting_quiet = Some(false);
                            by_itself = false;
                            waiting_since = Instant::now();
                            looked_midway = false;
                        }
                        last_activity = Instant::now();
                    }
                }
                // The wheel reads back through the output, or goes to a full-screen program.
                // Like the paging keys it is not typing. No other mouse event is acted on.
                Event::Mouse(mouse) => {
                    // The left button selects text, since capturing the mouse took that away
                    // from the terminal: drag, or double-click a word, or triple-click a line.
                    let at = (mouse.column.min(area.width.saturating_sub(1)), mouse.row.min(area.height.saturating_sub(1)));
                    match mouse.kind {
                        MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                            selection = match clicks.press(at, Instant::now()) {
                                2 => select::word_at(&shown, at),
                                3 => Some(select::line_at(&shown, at.1)),
                                _ => Some(select::Selection { anchor: at, head: at, dragging: true }),
                            };
                            copy_selection(selection.as_ref().filter(|chosen| !chosen.dragging), &shown, parser.screen(), record);
                            continue;
                        }
                        MouseEventKind::Drag(crossterm::event::MouseButton::Left) => {
                            if let Some(chosen) = selection.as_mut().filter(|chosen| chosen.dragging) {
                                chosen.head = at;
                            }
                            continue;
                        }
                        MouseEventKind::Up(crossterm::event::MouseButton::Left) => {
                            if let Some(chosen) = selection.as_mut().filter(|chosen| chosen.dragging) {
                                chosen.dragging = false;
                                if chosen.anchor == chosen.head {
                                    selection = None; // A plain click selects nothing.
                                }
                                copy_selection(selection.as_ref(), &shown, parser.screen(), record);
                            }
                            continue;
                        }
                        _ => {}
                    }
                    let Some(wheel) = keys::wheel(&mouse, keys::Modes::of(parser.screen())) else { continue };
                    selection = None;
                    let name = if mouse.kind == MouseEventKind::ScrollUp { "WheelUp" } else { "WheelDown" };
                    match wheel {
                        keys::Wheel::View(by) => {
                            record.event("wheel", json!({ "name": name, "bytes": "", "note": "scrollback" }));
                            scroll_view(&mut parser, by);
                        }
                        keys::Wheel::Program { bytes, note } => {
                            record.event(
                                "wheel",
                                json!({ "name": name, "bytes": String::from_utf8_lossy(&bytes), "note": note }),
                            );
                            parser.screen_mut().set_scrollback(0);
                            shell.write(&bytes);
                        }
                    }
                }
                Event::Paste(text) => {
                    selection = None;
                    record.event("paste", json!({ "text": text }));
                    parser.screen_mut().set_scrollback(0);
                    if let Some(offer) = suggestion.take_if(|offer| offer.visible) {
                        record.event("suggestion", json!({ "action": "dismissed", "command": offer.command, "key": "paste" }));
                        suggestion_news = Some(format!("`{}` was dismissed: they pasted something instead.", offer.command));
                    }
                    last_input = Instant::now();
                    quiet_looks = 0;
                    tracker.on_paste(Instant::now());
                    if parser.screen().bracketed_paste() {
                        shell.write(format!("\x1b[200~{text}\x1b[201~").as_bytes());
                    } else {
                        shell.write(text.as_bytes());
                    }
                }
                Event::Resize(cols, rows) => {
                    selection = None;
                    record.resize(cols, rows);
                    area = Rect::new(0, 0, cols, rows);
                    parser.screen_mut().set_size(nonzero(rows), nonzero(cols));
                    shell.resize(rows, cols);
                }
                _ => {}
            },
            Some(event) = async {
                tokio::select! {
                    Some(event) = app_rx.recv() => Some(event),
                    Some(event) = shell_rx.recv() => Some(event),
                    else => None,
                }
            } => match event {
                AppEvent::ShellOutput(bytes) => {
                    // New output moves the text; a finished selection would mark the wrong cells.
                    selection = selection.filter(|chosen| chosen.dragging);
                    record.output(&bytes);
                    parser.process(&bytes);
                    let now = Instant::now();
                    for mark in std::mem::take(&mut parser.callbacks_mut().found) {
                        match &mark {
                            digest::Mark::CommandStart(text) => record.event("command_start", json!({ "text": text })),
                            digest::Mark::Finished(status) => record.event("prompt_status", json!({ "exit": status })),
                            _ => {}
                        }
                        // Jane looks after each Enter; a command that ends later, or was typed ahead
                        // while another ran, has to be brought to her as well.
                        if tracker.on_mark(mark, now) && awaiting_quiet.is_none() {
                            awaiting_quiet = Some(false);
                            by_itself = true;
                            waiting_since = now;
                            looked_midway = false;
                        }
                    }
                    last_activity = now;
                    last_output = now;
                }
                AppEvent::ShellExited => {
                    let quick = started.elapsed() < Duration::from_secs(3);
                    break Ok(End::ShellExited(quick.then(|| LastScreen { text: parser.screen().contents(), kept: shell.kept })));
                }
                AppEvent::JaneSay { text, mood } => {
                    last_said = Instant::now();
                    avatar.say(&text, mood, area);
                    if let Some(keeper) = &keeper {
                        keeper.note(|machine| machine.said = avatar.spoken());
                    }
                }
                AppEvent::BetweenChallenges(now) => between = now,
                AppEvent::Suggest { command, comment, mood, teaching, reply } => {
                    last_said = Instant::now();
                    taught |= teaching;
                    let line = Prompt::new(&parser, &tracker, awaiting_quiet.is_none());
                    let visible = line.ready() && line.empty();
                    let mut result = if visible {
                        format!("shown: `{command}` is on the player's empty command line as ghost text. Your comment is in the bubble beside it. Tab types it in (without running it); any other key dismisses it.")
                    } else {
                        "held: the player is partway through a line or a program is running. It will show, with your comment, once their command line is empty, or be dropped if they press Enter on their own line first.".to_string()
                    };
                    if let Some(old) = suggestion.take() {
                        record.event("suggestion", json!({ "action": "replaced", "command": old.command }));
                        result.push_str(&format!(" It replaces your earlier suggestion `{}`, which was not taken.", old.command));
                    }
                    if !visible {
                        record.event("suggestion", json!({ "action": "held", "command": command, "comment": comment }));
                    }
                    // The frame below marks it shown and puts the comment in her bubble.
                    suggestion = Some(ghost::Ghost { command, comment, mood, visible, shown: false });
                    let _ = reply.send(result);
                }
                AppEvent::JaneUnreachable(line) => {
                    record.event("notice", json!({ "text": line }));
                    notice = Some((line, Instant::now()));
                }
                AppEvent::JaneThinking(thinking) => {
                    record.event("thinking", json!({ "on": thinking }));
                    avatar.set_thinking(thinking);
                }
                AppEvent::JaneDeep(deep) => {
                    record.event("deep", json!({ "on": deep }));
                    avatar.set_deep(deep);
                }
            },
            _ = tick.tick() => {
                // Jane is shown the live screen, and the command line is read from it, wherever
                // the player has scrolled to: reading back up the output does not hide a stall.
                let back = parser.screen().scrollback();
                parser.screen_mut().set_scrollback(0);
                if let Some(session_start) = awaiting_quiet {
                    if last_activity.elapsed() > Duration::from_millis(700) {
                        awaiting_quiet = None;
                        tracker.assume_prompt(Instant::now());
                        // Her first sign of life: a flicker once the player has run something.
                        if !session_start && jane_enabled {
                            avatar.appear(area);
                        }
                        let trigger = match (session_start, by_itself) {
                            (true, _) => jane::Trigger::SessionStart,
                            (false, true) => jane::Trigger::Finished,
                            (false, false) => jane::Trigger::Enter,
                        };
                        let news = suggestion_report(&mut suggestion_news, suggestion.as_ref());
                        observe(&observe_tx, record, parser.screen(), &mut tracker, trigger, news);
                    } else if !session_start && !looked_midway && waiting_since.elapsed() > Duration::from_secs(10) {
                        looked_midway = true;
                        let news = suggestion_report(&mut suggestion_news, suggestion.as_ref());
                        observe(&observe_tx, record, parser.screen(), &mut tracker, jane::Trigger::Enter, news);
                    }
                }
                if awaiting_quiet.is_none() {
                    let line = Prompt::new(&parser, &tracker, true);
                    // In front of a running program its output is no sign of the player.
                    let running = !line.ready();
                    let quiet_since = if running { last_input } else { last_input.max(last_output) };
                    let now = pace::Situation {
                        failing: tracker.recent_failures() >= jane::REPEATED_FAILURES,
                        begun: tracker.any_commands(),
                        between,
                        taught,
                    };
                    let since = pace::latest(&[quiet_since, last_said, last_look]);
                    if patience.next(now, quiet_looks).is_some_and(|wait| since.elapsed() >= wait) {
                        quiet_looks += 1;
                        last_look = Instant::now();
                        let trigger = jane::Trigger::Stall {
                            idle_secs: quiet_since.elapsed().as_secs(),
                            partial: if running { None } else { line.partial() },
                            running,
                            between,
                        };
                        let news = suggestion_report(&mut suggestion_news, suggestion.as_ref());
                        observe(&observe_tx, record, parser.screen(), &mut tracker, trigger, news);
                    }
                }
                parser.screen_mut().set_scrollback(back);
                if let Some(offer) = suggestion.as_mut() {
                    let line = Prompt::new(&parser, &tracker, awaiting_quiet.is_none());
                    offer.visible = line.ready() && line.empty();
                    if offer.visible && !offer.shown {
                        offer.shown = true;
                        record.event(
                            "suggestion",
                            json!({ "action": "shown", "command": offer.command, "comment": offer.comment }),
                        );
                        // The callout: she explains the command as it appears, not after Tab.
                        if !offer.comment.trim().is_empty() {
                            record.event(
                                "say",
                                json!({
                                    "text": offer.comment,
                                    "mood": format!("{:?}", offer.mood).to_lowercase(),
                                    "via": "suggestion",
                                }),
                            );
                            avatar.say(&offer.comment, offer.mood, area);
                        }
                    }
                }
                avatar.pin_bubble(suggestion.as_ref().is_some_and(|offer| offer.visible));
                let (cursor_row, cursor_col) = parser.screen().cursor_position();
                let ghost_at = suggestion
                    .as_ref()
                    .filter(|offer| offer.visible)
                    .and_then(|offer| ghost::place(area, (cursor_row, cursor_col), &offer.command));
                let screen = parser.screen();
                // Scrolled back, the player's line sits that many rows lower in the view, or is
                // off the bottom of it. (A suggestion is never visible then, so the ghost is not
                // drawn; see `Prompt::ready`.)
                let cursor_shown = (cursor_row as usize + back < area.height as usize).then(|| cursor_row + back as u16);
                let scrolled_note = term::scrolled_place(area, back);
                let occupied = |column: u16, row: u16| {
                    screen.cell(row, column).is_some_and(|cell| cell.has_contents())
                        || ghost_at.is_some_and(|at| row == at.row && column >= at.x && column < at.x + at.width)
                        || scrolled_note.is_some_and(|note| note.contains((column, row).into()))
                };
                avatar.update(area, cursor_shown.unwrap_or(area.height.saturating_sub(1)), &occupied);
                let drawn = terminal.draw(|frame| {
                    let screen = parser.screen();
                    term::draw(screen, frame.buffer_mut(), area);
                    if let Some(offer) = suggestion.as_ref().filter(|offer| offer.visible) {
                        ghost::render(frame.buffer_mut(), area, (cursor_row, cursor_col), &offer.command);
                    }
                    avatar.render(frame.buffer_mut(), area);
                    // What is on the screen, kept so that a selection copies what the player sees.
                    shown.clone_from(frame.buffer_mut());
                    if let Some(chosen) = &selection {
                        select::render(frame.buffer_mut(), area, chosen);
                    }
                    // Out of character: a plain line across the top when the model cannot be reached.
                    if let Some((line, since)) = &notice {
                        if since.elapsed() < Duration::from_secs(20) && area.height > 0 {
                            let style = ratatui::style::Style::default()
                                .fg(ratatui::style::Color::Black)
                                .bg(ratatui::style::Color::Yellow);
                            let text = format!(" {line} ");
                            frame.buffer_mut().set_stringn(0, 0, &text, area.width as usize, style);
                        }
                    }
                    term::draw_scrolled(frame.buffer_mut(), area, back);
                    if let Some(row) = cursor_shown.filter(|_| !screen.hide_cursor()) {
                        frame.set_cursor_position((cursor_col, row));
                    }
                });
                if let Err(error) = drawn {
                    break Err(error.into());
                }
            }
        }
    };

    // The last thing the player did, if Jane has not been shown it yet.
    if awaiting_quiet == Some(false) {
        parser.screen_mut().set_scrollback(0);
        observe(&observe_tx, record, parser.screen(), &mut tracker, jane::Trigger::Enter, None);
    }
    leave(jane, stop_jane, keeper, &shell, avatar.spoken()).await;
    end
}

/// Notes what Jane knows and what is running, before the machine is switched off (which happens
/// when `shell` is dropped). No model is asked and nothing here waits for long: the player is
/// on their way out.
async fn leave(
    jane: Option<tokio::task::JoinHandle<()>>,
    stop: tokio::sync::oneshot::Sender<()>,
    keeper: Option<Keeper>,
    shell: &shell::Shell,
    said: u32,
) {
    let Some(keeper) = keeper else { return };
    let _ = stop.send(());
    if let Some(jane) = jane {
        let _ = tokio::time::timeout(Duration::from_secs(2), jane).await;
    }
    // Nothing is found if the player left by ending the shell, which is the machine's first
    // process: then the look taken after Jane's last turn stands.
    let running = machine::running(&shell.container).await;
    let _ = keeper.save(|machine| {
        machine.open = false;
        machine.said = machine.said.max(said);
        if running.is_some() && !machine.waking {
            machine.running = running;
        }
    });
}
