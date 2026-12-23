//! Jane: the model that watches the player's terminal, reshapes the world and speaks.

use std::{
    io::Write,
    time::{Duration, Instant},
};

use anthropic::{
    types::beta::messages::{
        BetaCacheControl, BetaContentBlock, BetaEffortLevel, BetaFallbacksParam, BetaMessageParam,
        BetaOutputConfig, BetaStopReason, BetaTool, BetaToolResultBlockParam, BetaToolUseBlock,
        MessageCreateParams,
    },
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

mod design;
mod model;
mod scene;
mod words;

use crate::{AppEvent, record::Recorder, sprite::Mood};
use design::{Design, design};
pub use design::try_design;
use model::*;
pub use model::model;
pub use scene::*;

/// Why Jane is being shown the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Trigger {
    SessionStart,
    Enter,
    /// The player has sat at the prompt with no keys and no output.
    Stall {
        idle_secs: u64,
        /// What is typed on the line, if anything (empty when it is unknown).
        partial: Option<String>,
    },
}

impl Trigger {
    pub fn name(&self) -> &'static str {
        match self {
            Trigger::SessionStart => "session_start",
            Trigger::Enter => "enter",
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
        if older.trigger == Trigger::Enter {
            self.trigger = Trigger::Enter;
        }
        if let Some(old) = older.suggestion {
            self.suggestion = Some(match self.suggestion.take() {
                Some(new) if new != old => format!("{old} {new}"),
                Some(new) => new,
                None => old,
            });
        }
        if !older.digest.is_empty() {
            self.digest = if self.digest.is_empty() {
                older.digest
            } else {
                format!("{}\n{}", older.digest, self.digest)
            };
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

/// Jane's prompt: the part that is always true, then the scene this run plays in.
pub fn system_prompt(scene: Option<&Scene>) -> String {
    prompt(prompt_variant(), scene)
}

fn prompt(variant: &str, scene: Option<&Scene>) -> String {
    let facts = match scene {
        None => STOCK_SCENE.trim_end().to_string(),
        Some(scene) => format!(
            "no task was given. This machine's scene was written for this run alone and built just before the player arrived; no other player has seen it. The machine is called `{}`. The login showed:\n{}\n\nThe premise, which nothing on the machine states:\n{}\n\nWhat was planted, in the words of the scene's writer:\n{}\n\nThe build script's output, in case something did not take:\n{}",
            scene.hostname, scene.login, scene.premise, scene.notes, scene.log
        ),
    };
    if variant == "short" {
        return format!("{PROMPT}\nStarting state: {facts}\n");
    }
    let (before, after_stock) = LONG.split_once("{scene}").expect("the long prompt has a place for the scene");
    let after = if scene.is_some() { LONG_AFTER_WRITTEN } else { after_stock };
    let forks = if variant == "forks" { format!("\n{FORKS}") } else { String::new() };
    format!("{before}{facts}{after}{forks}")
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
    let run = tokio::process::Command::new("docker")
        .args(["exec", "-u", "root", container, "bash", "-lc", command])
        .kill_on_drop(true)
        .output();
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
            let event = AppEvent::Suggest { command, comment: input.comment, mood: input.mood, reply };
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
                return Ok("A design is already being worked out. It will reach you as its own message when it is ready; carry on until then.".into());
            }
            log("  design (started)");
            let _ = tx.send(AppEvent::JaneDeep(true));
            let (backend, record, tx, designs, designing) =
                (backend.clone(), record.clone(), tx.clone(), ctx.designs.clone(), ctx.designing.clone());
            tokio::spawn(async move {
                let result = design(&backend, &record, input).await;
                let _ = tx.send(AppEvent::JaneDeep(false));
                designing.store(false, std::sync::atomic::Ordering::SeqCst);
                let _ = designs.send(result);
            });
            Ok("Started. The design will reach you by itself in about a minute, as a message of its own; do not wait for it or ask again. Until then carry on as usual: watch, answer, teach.".into())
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
    let note = if observation.full_screen_program {
        " (a full-screen program is open)"
    } else {
        ""
    };
    let head = match &observation.trigger {
        Trigger::SessionStart => {
            return format!(
                "[session start: the player has just connected and has not typed anything]\n\n{digest}Screen:\n{}",
                observation.screen
            );
        }
        Trigger::Enter => format!("[the player pressed Enter{note}]"),
        Trigger::Stall { idle_secs, partial } => {
            let line = match partial.as_deref() {
                None => "an empty line".to_string(),
                Some("") => "something typed but not run".to_string(),
                Some(text) => format!("`{text}` typed but not run"),
            };
            format!(
                "[quiet for {idle_secs} s: no keys, no output, the player at the prompt with {line}. They have not asked for anything. {} of their last 5 commands failed]",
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
    look: std::sync::Arc<std::sync::Mutex<Look>>,
}

async fn turn(ctx: &Ctx, mut params: MessageCreateParams) -> anyhow::Result<MessageCreateParams> {
    let Ctx { backend, record, .. } = ctx;
    let Backend::Api(client) = backend else { anyhow::bail!("not the API backend") };
    for _ in 0..8 {
        let sent = Instant::now();
        let mut reply = client.beta().messages().create(&params).await?;
        let usage = &reply.usage;
        record.event(
            "reply",
            json!({
                "latency": (sent.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
                "model": format!("{:?}", reply.model),
                "input_tokens": usage.input_tokens,
                "output_tokens": usage.output_tokens,
                "cache_read_input_tokens": usage.cache_read_input_tokens,
                "cache_creation_input_tokens": usage.cache_creation_input_tokens,
                "stop_reason": reply.stop_reason.as_ref().map(|r| format!("{r:?}")),
                "tool_calls": reply.tool_uses().map(|call| call.name.as_str()).collect::<Vec<_>>(),
            }),
        );
        // If another model took over after a refusal, drop what the first one started.
        if let Some(at) = reply.content.iter().rposition(|block| block.kind() == "fallback") {
            let mut index = 0;
            reply.content.retain(|block| {
                let before = index < at;
                index += 1;
                !(before
                    && matches!(block, BetaContentBlock::Thinking(_) | BetaContentBlock::ToolUse(_)))
            });
        }
        reply
            .content
            .retain(|block| !matches!(block, BetaContentBlock::Text(text) if text.text.is_empty()));

        match &reply.stop_reason {
            Some(BetaStopReason::ToolUse) => {
                let mut results = Vec::new();
                for call in reply.tool_uses() {
                    results.push(run_tool(ctx, call).await);
                }
                params = params.add_message(reply).add_message(BetaMessageParam::user(results));
            }
            Some(BetaStopReason::PauseTurn) => params = params.add_message(reply),
            Some(BetaStopReason::EndTurn) => {
                if !reply.content.is_empty() {
                    params = params.add_message(reply);
                }
                return Ok(params);
            }
            other => anyhow::bail!("stopped: {other:?} {:?}", reply.stop_details),
        }
    }
    anyhow::bail!("no end of turn after 8 replies")
}

pub async fn run(
    container: String,
    mut observations: UnboundedReceiver<Observation>,
    tx: UnboundedSender<AppEvent>,
    record: Recorder,
    scene: Option<Scene>,
) {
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
        look: Default::default(),
    };
    let mut brain = match &ctx.backend {
        Backend::Api(_) => {
            let mut params = MessageCreateParams::new(model, Vec::<BetaMessageParam>::new(), 4096)
                .system(system_prompt(scene.as_ref()))
                .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Low))
                .cache_control(BetaCacheControl::ephemeral())
                .add_beta("server-side-fallback-2026-07-01")
                .fallbacks(BetaFallbacksParam::Default);
            params = params
                .add_tool(BetaTool::for_type::<WorldExec>("world_exec").description(WORLD_EXEC))
                .add_tool(BetaTool::for_type::<Say>("say").description(SAY))
                .add_tool(BetaTool::for_type::<Suggest>("suggest").description(SUGGEST))
                .add_tool(BetaTool::for_type::<Design>("design").description(DESIGN));
            Brain::Api(Box::new(params))
        }
        Backend::Local => {
            // `claude` reaches her tools through the bridge, which calls back here.
            let socket = crate::local::socket_path();
            let tools = ctx.clone();
            tokio::spawn(crate::local::serve_tools(socket.clone(), move |name, input| {
                let ctx = tools.clone();
                async move { run_named_tool(&ctx, &name, &input).await }
            }));
            let names: Vec<&str> = tool_specs().iter().map(|tool| tool.name).collect();
            match crate::local::Session::start(&system_prompt(scene.as_ref()), &model, "low", &socket, &names) {
                Ok(session) => Brain::Local(Box::new(session)),
                Err(error) => {
                    log(&format!("local backend: {error}"));
                    ctx.record.event("error", json!({ "message": format!("local backend: {error}") }));
                    let _ = ctx.tx.send(AppEvent::JaneUnreachable(unreachable(&error)));
                    return;
                }
            }
        }
    };
    let (tx, record) = (&ctx.tx, &ctx.record);
    let mut said_unreachable: Option<Instant> = None;

    loop {
        // A turn starts with something the player did, or with a design coming back.
        let text = tokio::select! {
            observation = observations.recv() => {
                let Some(mut observation) = observation else { break };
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
                    Ok(design) => format!("[The design you asked for is ready. The player has seen none of this. Build it when the moment is right, changing what no longer fits.]\n\n{design}"),
                    Err(problem) => format!("[The design you asked for did not arrive: {problem}]"),
                };
                record.event("design_delivered", json!({ "text": text }));
                text
            }
        };
        let _ = tx.send(AppEvent::JaneThinking(true));
        match brain.think(&ctx, text).await {
            Ok(()) => {}
            // A failed turn is dropped whole, so the history stays valid for the next one.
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
    }
}

/// The conversation with the model, kept in whichever form the backend needs.
enum Brain {
    /// The whole history, sent again each turn.
    Api(Box<MessageCreateParams>),
    /// A running `claude` process that keeps the history itself.
    Local(Box<crate::local::Session>),
}

impl Brain {
    /// One turn: Jane is told `text` and acts on it through her tools.
    async fn think(&mut self, ctx: &Ctx, text: String) -> anyhow::Result<()> {
        match self {
            Brain::Api(params) => {
                // A failed turn is dropped whole, so the history stays valid for the next one.
                let attempt = (**params).clone().add_message(BetaMessageParam::user(text));
                **params = turn(ctx, attempt).await?;
            }
            Brain::Local(session) => {
                let sent = Instant::now();
                let reply = session.turn(&text).await.map_err(anyhow::Error::msg)?;
                ctx.record.event(
                    "reply",
                    json!({
                        "latency": (sent.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
                        "model": reply.model,
                        "output_tokens": reply.output_tokens,
                        "stop_reason": reply.stop_reason,
                        "tool_calls": reply.tool_calls,
                    }),
                );
            }
        }
        Ok(())
    }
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
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_carries_a_written_scene_in_place_of_the_stock_one() {
        let scene = Scene { hostname: "tide".into(), premise: "the sea".into(), ..Default::default() };
        let prompt = system_prompt(Some(&scene));
        assert!(prompt.contains("the sea") && !prompt.contains("dead.letter"));
        assert!(system_prompt(None).contains("dead.letter"));
    }

    #[test]
    fn every_prompt_carries_the_scene_once() {
        let scene = Scene { premise: "the sea".into(), ..Default::default() };
        for variant in ["short", "long", "forks"] {
            assert_eq!(prompt(variant, None).matches("dead.letter` is still there").count(), 1, "{variant}");
            assert_eq!(prompt(variant, Some(&scene)).matches("the sea").count(), 1, "{variant}");
            assert_eq!(prompt(variant, None).matches("Starting state:").count(), 1, "{variant}");
            assert!(!prompt(variant, None).contains("{scene}"));
        }
        assert!(prompt("forks", None).starts_with(&prompt("long", None)));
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
        let stall = Trigger::Stall { idle_secs: 120, partial: None };
        let mut newer = look(stall.clone());
        newer.absorb(look(Trigger::Enter));
        assert_eq!(newer.trigger, Trigger::Enter);
        let mut newer = look(stall.clone());
        newer.absorb(look(stall.clone()));
        assert_eq!(newer.trigger, stall);
        assert!(describe(&newer).contains("quiet for 120 s"));
    }
}
