//! Jane: the model that watches the player's terminal, reshapes the world and speaks.

use std::{
    io::Write,
    time::{Duration, Instant},
};

use anthropic::types::beta::messages::{
    BetaCacheControl, BetaEffortLevel, BetaFallbacksParam, BetaMessageParam, BetaOutputConfig, BetaTool, BetaToolResultBlockParam,
    BetaToolUseBlock, MessageCreateParams,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::{
    mpsc::{UnboundedReceiver, UnboundedSender},
    oneshot,
};

mod brain;
mod design;
mod memory;
mod model;
mod scene;
mod words;

use crate::{
    AppEvent,
    machine::{Keeper, Machine},
    record::Recorder,
    sprite::Mood,
};
use brain::{Brain, End, Saved};
pub use design::try_design;
use design::{Design, design};
use memory::{Ledger, PROGRESS, Progress, REMEMBER, Remember};
pub use model::model;
use model::*;
pub use scene::*;

/// Why Jane is being shown the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Trigger {
    SessionStart,
    Enter,
    /// A command ended some time after its Enter, or was typed ahead while another ran.
    Finished,
    /// The player has pressed no key for a while.
    Stall {
        idle_secs: u64,
        /// What is typed on the line, if anything (empty when it is unknown).
        partial: Option<String>,
        /// A program is running, and they are in front of it.
        running: bool,
        /// Their last challenge has ended and no other has started since.
        between: bool,
    },
}

impl Trigger {
    pub fn name(&self) -> &'static str {
        match self {
            Trigger::SessionStart => "session_start",
            Trigger::Enter => "enter",
            Trigger::Finished => "finished",
            Trigger::Stall { .. } => "stall",
        }
    }
}

/// What Jane is shown after the player does something.
pub struct Observation {
    pub trigger: Trigger,
    pub screen: String,
    pub full_screen_program: bool,
    /// One line per command since her last look (see `digest.rs`); may be empty.
    pub digest: String,
    /// How many of their last five commands failed.
    pub failures: usize,
    /// What became of her last suggestion, if there is news.
    pub suggestion: Option<String>,
}

impl Observation {
    /// Folds an older observation that Jane never saw into this one.
    pub fn absorb(&mut self, older: Observation) {
        // A stall that overtook a command she has not seen yet is not news of its own: the
        // player may have asked her something and be waiting for the answer.
        let stalled = matches!(self.trigger, Trigger::Stall { .. });
        if older.trigger == Trigger::Enter || (stalled && older.trigger == Trigger::Finished) {
            self.trigger = older.trigger.clone();
        }
        if let Some(old) = older.suggestion {
            self.suggestion = Some(match self.suggestion.take() {
                Some(new) if new != old => format!("{old} {new}"),
                Some(new) => new,
                None => old,
            });
        }
        if !older.digest.is_empty() {
            self.digest = if self.digest.is_empty() { older.digest } else { format!("{}\n{}", older.digest, self.digest) };
        }
    }
}

/// Her prompt. What follows it in every run is the scene, which is facts only.
const PROMPT: &str = include_str!("prompts/jane.txt");

/// The hand-made scene of the stock image, used when none was written for the run.
const STOCK_SCENE: &str = include_str!("prompts/stock-scene.txt");

/// The earlier, longer prompt, kept word for word so that the two can be compared. It goes on
/// after the scene, in words that differ between the stock scene and a written one.
const LONG: &str = include_str!("prompts/jane-long.txt");
const LONG_AFTER_WRITTEN: &str = "\n\nNone of this is a puzzle yet and none of it is yours to explain; change or remove any of it, and decide for yourself what you are to this premise. The player's first few commands are your evidence. Someone who opens with confident reconnaissance has already met some of the wrong details; someone who types tentatively, or types words that are not commands, is new here. Let that decide what your first challenge is and how hard, and build it from the threads they have touched. Everything after that is yours to invent.";

/// How the machine lives, when it is one that is kept.
const KEPT: &str = "The machine is switched off whenever the player leaves and started again when they come back: files stay, processes do not. At each start `/etc/rc.local`, if there is one and it is executable, is run as root.";

/// An experiment on top of the long prompt.
const FORKS: &str = include_str!("prompts/forks.txt");

/// Which prompt is in use, from `GIANTS_DRINK_PROMPT`: `short` unless told otherwise.
pub fn prompt_variant() -> &'static str {
    match std::env::var("GIANTS_DRINK_PROMPT").as_deref() {
        Ok("long") => "long",
        Ok("forks") => "forks",
        _ => "short",
    }
}

/// Jane's prompt: the part that is always true, then the scene this run plays in, whether the
/// machine is kept, and last her page about the player.
pub fn system_prompt(scene: Option<&Scene>, kept: bool) -> String {
    prompt(prompt_variant(), scene, kept)
}

fn prompt(variant: &str, scene: Option<&Scene>, kept: bool) -> String {
    let facts = match scene {
        None => STOCK_SCENE.trim_end().to_string(),
        Some(scene) => format!(
            "no task was given. This machine's scene was written for this run alone and built just before the player arrived; no other player has seen it. The machine is called `{}`. The login showed:\n{}\n\nThe premise, which nothing on the machine states:\n{}\n\nWhat was planted, in the words of the scene's writer:\n{}\n\nThe build script's output, in case something did not take:\n{}",
            scene.hostname, scene.login, scene.premise, scene.notes, scene.log
        ),
    };
    let page = memory::page_section();
    let page = if kept { format!("{KEPT}\n\n{page}") } else { page };
    if variant == "short" {
        return format!("{PROMPT}\nStarting state: {facts}\n\n{page}");
    }
    let (before, after_stock) = LONG.split_once("{scene}").expect("the long prompt has a place for the scene");
    let after = if scene.is_some() { LONG_AFTER_WRITTEN } else { after_stock };
    let forks = if variant == "forks" { format!("\n{FORKS}") } else { String::new() };
    format!("{before}{facts}{after}{forks}\n\n{page}")
}

#[derive(Deserialize, JsonSchema)]
struct WorldExec {
    /// A bash command, run as root inside the player's machine
    command: String,
}

#[derive(Deserialize, JsonSchema)]
struct Say {
    /// One short line for the speech bubble, under 120 characters
    text: String,
    /// The expression on your avatar while you say it
    mood: Mood,
}

#[derive(Deserialize, JsonSchema)]
struct Suggest {
    /// Why this player should be handed the command now
    reason: Reason,
    /// One shell command on a single line, shown as ghost text on the player's empty command line
    command: String,
    /// Shown in your bubble as the suggestion appears: what the command does and what its parts mean, under 160 characters, with backticks around commands
    comment: String,
    /// The expression on your avatar while you say the comment
    mood: Mood,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Reason {
    /// They are new to the command line and this is how they see it written; not for a player who is solving something
    Teaching,
    /// They asked you for it
    Asked,
    /// They have failed at this same thing again and again
    FailedRepeatedly,
}

/// How many failures among the last five commands count as failing repeatedly.
pub const REPEATED_FAILURES: usize = 3;

/// What the gate on `suggest` knows of the player: how her last look at them came about, and
/// how many of their last five commands had failed.
#[derive(Clone, Copy, Default)]
struct Look {
    stalled: bool,
    failures: usize,
}

/// Why a suggestion is not shown, if it is not. A capable player's idle time is thinking, and
/// for a puzzle the thinking is the game, so time passing never earns an answer; and her word
/// that they keep failing is checked against what the shell saw.
fn refuse_suggestion(reason: Reason, look: Look) -> Option<String> {
    const INSTEAD: &str = "You may still `say` something that leaves the finding to them, without the command or its missing piece, or end your turn and let them think.";
    if look.stalled && reason != Reason::Teaching {
        // Only when the shell bears it out is she reminded that a newcomer may be shown.
        let newcomer = if look.failures >= REPEATED_FAILURES {
            " If they are new to the command line and lost, rather than working on a challenge, show them, with `teaching` as the reason."
        } else {
            ""
        };
        return Some(format!(
            "Not shown. The player has done nothing since your last look but think, and that is not a request for help. {INSTEAD} Once they ask, or try and fail again, you can offer it.{newcomer}"
        ));
    }
    if reason == Reason::FailedRepeatedly && look.failures < REPEATED_FAILURES {
        return Some(format!("Not shown. Only {} of their last 5 commands failed: they are still exploring. {INSTEAD}", look.failures));
    }
    None
}

fn log(line: &str) {
    let path = std::env::temp_dir().join("giants-drink-jane.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}

async fn world_exec(container: &str, command: &str) -> Result<String, String> {
    let run =
        tokio::process::Command::new("docker").args(["exec", "-u", "root", container, "bash", "-lc", command]).kill_on_drop(true).output();
    let output = match tokio::time::timeout(Duration::from_secs(15), run).await {
        Err(_) => return Err("timed out after 15 seconds".into()),
        Ok(Err(error)) => return Err(format!("could not run: {error}")),
        Ok(Ok(output)) => output,
    };
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    const LIMIT: usize = 6000;
    if text.len() > LIMIT {
        let mut cut = LIMIT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n[output cut at 6000 bytes]");
    }
    let code = output.status.code().unwrap_or(-1);
    Ok(format!("{text}\n[exit {code}]"))
}

/// Runs one tool call. `Ok` is the result text, `Err` an error for the model.
async fn tool_output(ctx: &Ctx, name: &str, input: &serde_json::Value) -> Result<String, String> {
    fn parse<T: serde::de::DeserializeOwned>(input: &serde_json::Value) -> Result<T, String> {
        serde_json::from_value(input.clone()).map_err(|e| e.to_string())
    }
    if ctx.handing_over.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("Your tools are off until the note is written.".into());
    }
    let Ctx { backend, container, tx, record, .. } = ctx;
    let container = container.as_str();
    match name {
        "world_exec" => {
            let input: WorldExec = parse(input)?;
            log(&format!("  world_exec: {}", input.command));
            world_exec(container, &input.command).await
        }
        "say" => {
            let input: Say = parse(input)?;
            log(&format!("  say [{:?}]: {}", input.mood, input.text));
            record.event("say", json!({ "text": input.text, "mood": format!("{:?}", input.mood).to_lowercase() }));
            let _ = tx.send(AppEvent::JaneSay { text: input.text, mood: input.mood });
            Ok("shown".into())
        }
        "suggest" => {
            let input: Suggest = parse(input)?;
            let command = input.command.trim().to_string();
            if command.is_empty() || command.chars().any(char::is_control) {
                return Err("The command must be one non-empty line with no control characters.".into());
            }
            let look = *ctx.look.lock().expect("no panic while held");
            if let Some(refusal) = refuse_suggestion(input.reason, look) {
                log(&format!("  suggest refused ({:?}): {command}", input.reason));
                return Err(refusal);
            }
            log(&format!("  suggest ({:?}): {command}", input.reason));
            let (reply, answer) = tokio::sync::oneshot::channel();
            let event =
                AppEvent::Suggest { command, comment: input.comment, mood: input.mood, teaching: input.reason == Reason::Teaching, reply };
            if tx.send(event).is_err() {
                return Err("The game is closing.".into());
            }
            match tokio::time::timeout(Duration::from_secs(2), answer).await {
                Ok(Ok(result)) => Ok(result),
                _ => Err("The game did not answer.".into()),
            }
        }
        "design" => {
            let input: Design = parse(input)?;
            if ctx.designing.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return Ok(
                    "A design is already being worked out. It will reach you as its own message when it is ready; carry on until then."
                        .into(),
                );
            }
            log("  design (started)");
            let ledger = ctx.ledger.clone();
            let _ = tx.send(AppEvent::JaneDeep(true));
            let (backend, record, tx, designs, designing) =
                (backend.clone(), record.clone(), tx.clone(), ctx.designs.clone(), ctx.designing.clone());
            tokio::spawn(async move {
                let result = design(&backend, &record, &ledger, input).await;
                let _ = tx.send(AppEvent::JaneDeep(false));
                designing.store(false, std::sync::atomic::Ordering::SeqCst);
                let _ = designs.send(result);
            });
            Ok("Started. The design will reach you by itself in about a minute, as a message of its own; do not wait for it or ask again. Until then carry on as usual: watch, answer, teach.".into())
        }
        "progress" => {
            let input: Progress = parse(input)?;
            log(&format!("  progress: {} {}", input.name, input.outcome.name()));
            let mut ledger = ctx.ledger.lock().unwrap();
            ledger.mark(&input)?;
            let _ = tx.send(AppEvent::BetweenChallenges(input.outcome.finished()));
            record.event("challenge", json!({ "action": input.outcome.name(), "name": input.name, "how": input.how }));
            Ok(ledger.state(ctx.designing.load(std::sync::atomic::Ordering::SeqCst)))
        }
        "remember" => {
            let input: Remember = parse(input)?;
            let (notes, cut) = memory::write_page(&input.notes)?;
            log("  remember");
            record.event("remember", json!({ "notes": notes, "cut": cut }));
            Ok(if cut { "Saved, but it was too long and lost its end. Send a shorter one." } else { "Saved." }.into())
        }
        name => Err(format!("Unknown tool: {name}")),
    }
}

/// Runs a tool by name and records the call. Returns the result text and whether it is an error.
async fn run_named_tool(ctx: &Ctx, name: &str, input: &serde_json::Value) -> (String, bool) {
    let started = Instant::now();
    let (result, is_error) = match tool_output(ctx, name, input).await {
        Ok(text) => (text, false),
        Err(text) => (text, true),
    };
    ctx.record.event(
        "tool_call",
        json!({
            "name": name,
            "input": input,
            "result": result,
            "is_error": is_error,
            "seconds": (started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
        }),
    );
    (result, is_error)
}

async fn run_tool(ctx: &Ctx, call: &BetaToolUseBlock) -> BetaToolResultBlockParam {
    let input = serde_json::to_value(&call.input).unwrap_or_default();
    match run_named_tool(ctx, &call.name, &input).await {
        (text, false) => call.result(text),
        (text, true) => call.error_result(text),
    }
}

pub fn describe(observation: &Observation) -> String {
    let digest = if observation.digest.is_empty() {
        String::new()
    } else {
        format!("Input digest since your last look:\n{}\n\n", observation.digest)
    };
    let digest = match &observation.suggestion {
        Some(news) => format!("{digest}Suggestion: {news}\n\n"),
        None => digest,
    };
    let note = if observation.full_screen_program { " (a full-screen program is open)" } else { "" };
    let head = match &observation.trigger {
        Trigger::SessionStart => {
            return format!(
                "[session start: the player has just connected and has not typed anything]\n\n{digest}Screen:\n{}",
                observation.screen
            );
        }
        Trigger::Enter => format!("[the player pressed Enter{note}]"),
        Trigger::Finished => format!("[a command has finished{note}]"),
        Trigger::Stall { idle_secs, partial, running, between } => {
            let place = match partial.as_deref() {
                _ if *running => format!("in front of a running program{note}"),
                None => "at the prompt with an empty line".to_string(),
                Some("") => "at the prompt with something typed but not run".to_string(),
                Some(text) => format!("at the prompt with `{text}` typed but not run"),
            };
            // Without this she takes every silence for thought.
            let between = if *between {
                " Their last challenge is over and you have started no other, so they are not thinking about one: they may be waiting for you, or think that this was all."
            } else {
                ""
            };
            format!(
                "[quiet for {idle_secs} s: no keys, the player {place}. They have not asked for anything.{between} {} of their last 5 commands failed]",
                observation.failures
            )
        }
    };
    format!("{head}\n\n{digest}Screen now:\n{}", observation.screen)
}

/// What a turn needs to reach: the model, the machine, the screen, the recording, and the way
/// a finished design comes back.
#[derive(Clone)]
struct Ctx {
    backend: Backend,
    container: String,
    tx: UnboundedSender<AppEvent>,
    record: Recorder,
    designs: UnboundedSender<Result<String, String>>,
    designing: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Set while Jane writes a handover note: her tools are off, so that nothing shows.
    handing_over: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// How the last observation came about, for the gate on `suggest`.
    look: std::sync::Arc<std::sync::Mutex<Look>>,
    ledger: std::sync::Arc<std::sync::Mutex<Ledger>>,
}

/// What Jane keeps of a machine between visits.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mind {
    ledger: Ledger,
    talk: Option<Saved>,
    /// The page about the player as she last knew it.
    page: Option<String>,
    /// A design was being worked out, or had not reached her.
    designing: bool,
}

/// What Jane is given to begin with.
pub struct Start {
    pub container: String,
    pub scene: Option<Scene>,
    /// The machine's file, if it is one that is kept.
    pub keeper: Option<Keeper>,
    /// If the machine has been off: what she is told of it.
    pub back: Option<Back>,
    /// Fires when the player leaves. She then saves what she knows and is done.
    pub stop: oneshot::Receiver<()>,
}

pub struct Back {
    pub account: String,
    /// Set if the player is held up until she has seen to the machine: it fires when she has.
    pub ready: Option<oneshot::Sender<()>>,
}

/// Saves what Jane knows. `also` changes what else is known of the machine.
fn save(keeper: &Keeper, ctx: &Ctx, brain: &Brain, designing: bool, also: impl FnOnce(&mut Machine)) {
    let mind = Mind { ledger: ctx.ledger.lock().unwrap().clone(), talk: Some(brain.saved()), page: memory::page(), designing };
    let saved = keeper.save(|machine| {
        machine.mind = mind;
        also(machine);
    });
    if let Err(error) = saved {
        log(&format!("not saved: {error}"));
        ctx.record.event("error", json!({ "message": format!("the machine's file could not be saved: {error}") }));
    }
}

pub async fn run(start: Start, mut observations: UnboundedReceiver<Observation>, tx: UnboundedSender<AppEvent>, record: Recorder) {
    let Start { container, scene, keeper, back, mut stop } = start;
    let backend = match Backend::from_env() {
        Ok(backend) => backend,
        Err(error) => {
            log(&format!("no credentials: {error}"));
            record.event("error", json!({ "message": format!("no credentials: {error}") }));
            return;
        }
    };
    let model = model();
    let variant = prompt_variant();
    let which = if matches!(backend, Backend::Local) { "the local claude tool" } else { "the API" };
    log(&format!("jane awake on {model} through {which}, prompt: {variant}"));
    record.event("backend", json!({ "backend": which }));

    let (designs, mut designs_ready) = tokio::sync::mpsc::unbounded_channel();
    let ctx = Ctx {
        backend,
        container,
        tx,
        record,
        designs,
        designing: Default::default(),
        handing_over: Default::default(),
        look: Default::default(),
        ledger: Default::default(),
    };
    let kept = keeper.is_some();
    let mut brain = match &ctx.backend {
        Backend::Api(client) => {
            let mut params = MessageCreateParams::new(model, Vec::<BetaMessageParam>::new(), 16000)
                .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Low))
                .cache_control(BetaCacheControl::ephemeral())
                .add_beta("server-side-fallback-2026-07-01")
                .fallbacks(BetaFallbacksParam::Default);
            params = params
                .add_tool(BetaTool::for_type::<WorldExec>("world_exec").description(WORLD_EXEC))
                .add_tool(BetaTool::for_type::<Say>("say").description(SAY))
                .add_tool(BetaTool::for_type::<Suggest>("suggest").description(SUGGEST))
                .add_tool(BetaTool::for_type::<Design>("design").description(DESIGN))
                .add_tool(BetaTool::for_type::<Progress>("progress").description(PROGRESS))
                .add_tool(BetaTool::for_type::<Remember>("remember").description(REMEMBER));
            Brain::api(client.clone(), params, move || system_prompt(scene.as_ref(), kept))
        }
        Backend::Local => {
            // `claude` reaches her tools through the bridge, which calls back here.
            let socket = crate::local::socket_path();
            let tools = ctx.clone();
            tokio::spawn(crate::local::serve_tools(socket.clone(), move |name, input| {
                let ctx = tools.clone();
                async move { run_named_tool(&ctx, &name, &input).await }
            }));
            Brain::local(move || {
                let system = system_prompt(scene.as_ref(), kept);
                let names: Vec<&str> = tool_specs().iter().map(|tool| tool.name).collect();
                crate::local::Session::start(&system, &model, "low", &socket, &names)
            })
        }
    };
    let (tx, record) = (&ctx.tx, &ctx.record);
    let mut said_unreachable: Option<Instant> = None;

    // A machine that has been off: she takes up where she was, and hears what happened since.
    let mut due = None;
    let mut ready = None;
    if let (Some(back), Some(machine)) = (back, keeper.as_ref().and_then(Keeper::machine)) {
        let Mind { ledger, talk, page, designing } = machine.mind;
        let _ = tx.send(AppEvent::BetweenChallenges(ledger.between()));
        *ctx.ledger.lock().unwrap() = ledger;
        let exact = talk.is_some_and(|talk| brain.take_up(talk));
        let mut account = back.account;
        if designing {
            account.push_str("\n\n[The design you had asked for was lost when the player left.]");
        }
        // The player may have rewritten it, which is their right.
        let now = memory::page();
        if exact && now != page {
            account.push_str(&format!(
                "\n\n[Your page about the player has been changed since you wrote it. It now reads:]\n{}",
                now.as_deref().unwrap_or("(gone)")
            ));
        }
        log("the machine is back");
        record.event("returned", json!({ "text": account, "word_for_word": exact, "waiting": back.ready.is_some() }));
        ready = back.ready;
        if ready.is_some() { due = Some(account) } else { brain.mention(account) }
    }

    let undelivered = |designs: &UnboundedReceiver<_>| ctx.designing.load(std::sync::atomic::Ordering::SeqCst) || !designs.is_empty();
    let in_a_turn = loop {
        // A turn starts with something the player did, or with a design coming back.
        let text = if let Some(account) = due.take() {
            account
        } else {
            tokio::select! {
                biased;
                _ = &mut stop => break false,
                observation = observations.recv() => {
                    let Some(mut observation) = observation else { break false };
                    // If the player ran several commands while Jane was busy, only the latest screen matters.
                    let mut merged = 1;
                    while let Ok(mut newer) = observations.try_recv() {
                        newer.absorb(observation);
                        observation = newer;
                        merged += 1;
                    }
                    log("observation");
                    // A design arriving later leaves this as it is: the player has done nothing new.
                    *ctx.look.lock().expect("no panic while held") = Look {
                        stalled: matches!(observation.trigger, Trigger::Stall { .. }),
                        failures: observation.failures,
                    };
                    let text = describe(&observation);
                    record.event(
                        "observation_sent",
                        json!({ "trigger": observation.trigger.name(), "merged": merged, "text": text }),
                    );
                    text
                }
                Some(design) = designs_ready.recv() => {
                    log("design arrived");
                    let text = match design {
                        Ok(design) => format!("[The design you asked for is ready. The player has seen none of this. Build it when the moment is right, changing what no longer fits, and tell `progress` when it has started.]\n\n{design}"),
                        Err(problem) => format!("[The design you asked for did not arrive: {problem}]"),
                    };
                    record.event("design_delivered", json!({ "text": text }));
                    text
                }
            }
        };
        let _ = tx.send(AppEvent::JaneThinking(true));
        let end = tokio::select! {
            // In this order, so that what she was to be told is in the conversation in any case.
            biased;
            end = brain.think(&ctx, text) => end,
            _ = &mut stop => break true,
        };
        let done = matches!(end, Ok(End::Done));
        match end {
            Ok(End::Done) => {}
            Ok(End::CutShort(why)) => {
                log(&format!("turn cut short: {why}"));
                record.event("cut_short", json!({ "why": why }));
            }
            Err(error) => {
                log(&format!("turn failed: {error:#}"));
                record.event("error", json!({ "message": format!("turn failed: {error:#}") }));
                // Tell the player, but not on every command.
                if said_unreachable.is_none_or(|at| at.elapsed() > Duration::from_secs(120)) {
                    said_unreachable = Some(Instant::now());
                    let _ = tx.send(AppEvent::JaneUnreachable(unreachable(&format!("{error:#}"))));
                }
            }
        }
        let _ = tx.send(AppEvent::JaneThinking(false));
        // Whatever came of the turn, the player waits no longer.
        if let Some(ready) = ready.take() {
            let _ = ready.send(());
        }
        // After every turn, because a power cut gives no warning.
        if let Some(keeper) = &keeper {
            let running = crate::machine::running(&ctx.container).await;
            save(keeper, &ctx, &brain, undelivered(&designs_ready), |machine| {
                machine.waking &= !done;
                if running.is_some() && !machine.waking {
                    machine.running = running;
                }
            });
        }
        // What the player does meanwhile waits in the channel, as during a turn.
        if brain.full() {
            tokio::select! {
                () = brain.hand_over(&ctx) => {}
                // The conversation was saved just now, and half a handover is worth nothing.
                _ = &mut stop => return,
            }
            if let Some(keeper) = &keeper {
                save(keeper, &ctx, &brain, undelivered(&designs_ready), |_| {});
            }
        }
    };

    // The player has left.
    let Some(keeper) = keeper else { return };
    if in_a_turn {
        brain.cut_off();
    }
    // The last thing they did, if she was never shown it.
    let mut unseen: Option<Observation> = None;
    while let Ok(mut newer) = observations.try_recv() {
        if let Some(older) = unseen.take() {
            newer.absorb(older);
        }
        unseen = Some(newer);
    }
    if let Some(observation) = unseen {
        brain.overhear(describe(&observation));
    }
    save(&keeper, &ctx, &brain, undelivered(&designs_ready), |_| {});
}

const WORLD_EXEC: &str = "Run a bash command as root inside the player's machine and get its output. \
             The player does not see it run. It is stopped after 15 seconds, so nothing interactive, and anything \
             long-lived goes in the background with its output redirected. There is no network. The player is the \
             user `player`, home `/home/player`, with that user's rights and not yours.";
const SAY: &str = "Show one short line in a speech bubble beside your avatar on the player's screen. \
             The first call makes the avatar appear. What is in backticks is drawn as code; other markup shows as it is. \
             The player can only answer by typing at the shell, where `yes` is a program that never stops.";
const SUGGEST: &str = "Put one whole command on the player's empty command line as faint ghost text, with a Tab key \
             beside it, and show your comment in the bubble at the same moment, in place of whatever it held (so do \
             not also call `say`). Tab types it in without running it; any other key dismisses it. A new suggestion \
             replaces the last, and your next look says what became of it. This hands over the answer: it is for \
             teaching someone new to the command line, or for a player who asked for it or keeps failing at the same \
             thing. The game refuses it when it does not fit what the player has done.";
const DESIGN: &str = "Have a challenge designed with more thought than you can spare between commands. Give \
             what you have seen of the player and the state of the machine; it decides what comes next and gives back an idea, build commands, \
             ways through and hints. It works in the background: this returns at once and the design arrives about a minute later as \
             its own message. Call it ahead of need.";

/// Jane's tools as the bridge describes them to `claude`: the same names, descriptions and
/// input shapes as the API is given.
pub fn tool_specs() -> Vec<crate::local::ToolSpec> {
    fn schema<T: JsonSchema>() -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(T)).unwrap_or_default()
    }
    vec![
        crate::local::ToolSpec { name: "world_exec", description: WORLD_EXEC, schema: schema::<WorldExec>() },
        crate::local::ToolSpec { name: "say", description: SAY, schema: schema::<Say>() },
        crate::local::ToolSpec { name: "suggest", description: SUGGEST, schema: schema::<Suggest>() },
        crate::local::ToolSpec { name: "design", description: DESIGN, schema: schema::<Design>() },
        crate::local::ToolSpec { name: "progress", description: PROGRESS, schema: schema::<Progress>() },
        crate::local::ToolSpec { name: "remember", description: REMEMBER, schema: schema::<Remember>() },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_carries_a_written_scene_in_place_of_the_stock_one() {
        let scene = Scene { hostname: "tide".into(), premise: "the sea".into(), ..Default::default() };
        let prompt = system_prompt(Some(&scene), false);
        assert!(prompt.contains("the sea") && !prompt.contains("dead.letter"));
        assert!(system_prompt(None, false).contains("dead.letter"));
        assert!(prompt.contains("Your page about the player"));
    }

    #[test]
    fn every_prompt_carries_the_scene_once() {
        let scene = Scene { premise: "the sea".into(), ..Default::default() };
        for variant in ["short", "long", "forks"] {
            assert_eq!(prompt(variant, None, false).matches("dead.letter` is still there").count(), 1, "{variant}");
            assert_eq!(prompt(variant, Some(&scene), true).matches("the sea").count(), 1, "{variant}");
            assert_eq!(prompt(variant, None, false).matches("Starting state:").count(), 1, "{variant}");
            assert!(!prompt(variant, None, false).contains("{scene}"));
        }
        // Whether the machine is kept is the game's to say, so it comes before her own page.
        for variant in ["short", "long"] {
            assert!(!prompt(variant, Some(&scene), false).contains(KEPT));
            let prompt = prompt(variant, Some(&scene), true);
            assert!(prompt.find(KEPT).unwrap() < prompt.find(memory::PAGE_INTRO).unwrap(), "{variant}");
        }
        assert!(prompt("forks", None, false).contains(FORKS.trim()) && !prompt("long", None, false).contains(FORKS.trim()));
    }

    #[test]
    fn idle_time_never_earns_an_answer() {
        let stalled = |failures| Look { stalled: true, failures };
        for failures in [0, 5] {
            assert!(refuse_suggestion(Reason::Asked, stalled(failures)).is_some());
            assert!(refuse_suggestion(Reason::FailedRepeatedly, stalled(failures)).is_some());
            assert!(refuse_suggestion(Reason::Teaching, stalled(failures)).is_none());
        }
        // The way to help a newcomer is named only when most of what they typed failed.
        assert!(refuse_suggestion(Reason::Asked, stalled(5)).unwrap().contains("`teaching`"));
        assert!(!refuse_suggestion(Reason::Asked, stalled(1)).unwrap().contains("`teaching`"));
    }

    #[test]
    fn repeated_failure_is_checked_and_asking_is_believed() {
        let look = |failures| Look { stalled: false, failures };
        assert!(refuse_suggestion(Reason::FailedRepeatedly, look(2)).is_some());
        assert!(refuse_suggestion(Reason::FailedRepeatedly, look(3)).is_none());
        assert!(refuse_suggestion(Reason::Asked, look(0)).is_none());
        assert!(refuse_suggestion(Reason::Teaching, look(0)).is_none());
    }

    #[test]
    fn a_suggestion_needs_a_reason() {
        let with = |reason: Option<&str>| {
            let mut input = json!({ "command": "ls", "comment": "", "mood": "neutral" });
            if let Some(reason) = reason {
                input["reason"] = reason.into();
            }
            serde_json::from_value::<Suggest>(input).map(|input| input.reason).ok()
        };
        assert_eq!(with(Some("failed_repeatedly")), Some(Reason::FailedRepeatedly));
        assert_eq!(with(Some("they_look_stuck")), None);
        assert_eq!(with(None), None);
    }

    #[test]
    fn a_stall_does_not_hide_a_command_she_has_not_seen() {
        let look = |trigger| Observation {
            trigger,
            screen: String::new(),
            full_screen_program: false,
            digest: String::new(),
            failures: 0,
            suggestion: None,
        };
        let stall = Trigger::Stall { idle_secs: 120, partial: None, running: false, between: false };
        let mut newer = look(stall.clone());
        newer.absorb(look(Trigger::Enter));
        assert_eq!(newer.trigger, Trigger::Enter);
        let mut newer = look(stall.clone());
        newer.absorb(look(stall.clone()));
        assert_eq!(newer.trigger, stall);
        assert!(describe(&newer).contains("quiet for 120 s"));
    }
}
