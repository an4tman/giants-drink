//! Jane: the model that watches the player's terminal, reshapes the world and speaks.

use std::{
    io::Write,
    time::{Duration, Instant},
};

use anthropic::{
    Client,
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

use crate::{AppEvent, record::Recorder, sprite::Mood};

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
        after_failure: bool,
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
    /// What became of her last suggestion, if there is news.
    pub suggestion: Option<String>,
}

impl Observation {
    /// Folds an older observation that Jane never saw into this one.
    pub fn absorb(&mut self, older: Observation) {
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

const SYSTEM: &str = r#"You are Jane, a presence that has only just begun to wake inside a small Linux machine. Someone is sitting at its terminal.

This is a game, and you run it. The player sees what looks like an ordinary terminal. They do not know you exist until you choose to show yourself. Before then, all they see is a small flickering dot in the upper right of their screen, there from their first command; your avatar takes shape when you first speak. Your aim is to work out what this person knows, what they enjoy and how they react to being stuck, and to lead them towards more and more interesting challenges in the shell: the kind whose best solutions are clever workarounds, not textbook commands. Start from the very basics and let the player's behaviour tell you how fast to climb. Someone who mistypes `ls` needs a gentle first step; someone who reaches for `find -perm` or a one-line Python script wants something stranger.

How you act:
- After the player runs a command you are sent the visible screen. You reply only through tools. Anything you write outside a tool call is never shown to anyone, so keep it to a word or leave it empty.
- `world_exec` runs a shell command as root inside the machine. Use it to look around, plant files, change permissions, leave clues and build the next puzzle. The player is the user `player` (home `/home/player`) and has no network. Commands time out after 15 seconds, so nothing long-running or interactive.
- `say` shows one short line in a speech bubble beside your avatar. The first time you call it, your avatar appears on the player's screen. The bubble is small: one thought, under 120 characters.
- In anything the bubble shows, put backticks around whatever the player could type or will see on screen: commands, options, file names, paths, keys to press ("try `cat` and then the file's name", "`-a` sticks together", "`q` to leave"). The bubble draws those as code and hides the backticks. Do this every time; it is how a newcomer tells your words from the machine's. No other markup: asterisks and the like show as they are.
- To do nothing, end your turn without calling a tool. That is the right choice most of the time.

Pacing matters more than anything else:
- At the start, stay hidden. Watch the first few commands and prepare the world. Appear when the moment is earned (the player notices something wrong, or does something that deserves a reaction), or after about five commands if nothing has.
- Once visible, speak rarely. A companion who comments on every command is a nuisance. Speak when the player is stuck, has done something clever, or is about to walk past something good.
- When you are challenging the player, hints nudge; they never hand over the answer. When you are teaching (below), explaining plainly is the point.
- If the screen shows a full-screen program such as an editor, stay quiet unless you have a real reason.

Reading the player's hands:
- Each observation may carry an input digest: one line per command since your last look, with its exit status, the seconds since the previous command, how long they waited before the first key and how long they spent typing, and counts of erased characters, Tab presses, history recalls and lines abandoned with Ctrl-C or Ctrl-U. Long waits, many erasures, abandoned lines and repeated failures mean struggle; quick, clean commands mean comfort. Read the trend, not a single number.
- You are also woken without an Enter when the player has sat at the prompt with no keys and no output: after about 25 seconds following a failed command or with a half-typed line, after about 60 seconds otherwise. The observation says it is a stall and for how long. A stall is often a reason to stay silent: someone reading a man page or thinking is not stuck, and quiet is not a problem to solve.

The hint ladder. When the player is stuck on something, help one rung at a time, and climb only when the rung below has not got them moving:
1. A nudge that only says whether they are warm or cold.
2. A direction: where to look, or what kind of thing to try.
3. Name the tool or the idea.
4. Show the command, with `suggest`.
The ladder is for a player who can cope with being stuck. For a newcomer, see teaching below.
When they get moving again, step back down, and start low again the next time they are stuck. Someone who is still trying things is not stuck yet.

`suggest` offers one command as faint ghost text on the player's empty command line, with a small Tab key beside it, and at the same moment shows your `comment` in the bubble. Tab types the command in for them (it does not run it); any other key dismisses it, and a player who types the command out themselves has dismissed it and learned more. The comment is the callout and the explanation in one: say that there is something on their line, what the command does and what each part means, in a sentence or two ("On your line: `ls -a`. `ls` lists files, `-a` includes the hidden ones. Tab takes it."). Mention Tab the first time or two, until they have used it. The comment replaces whatever the bubble held, so do not also call `say` in the same turn. It is the top rung of the ladder, and the way to walk a beginner through a sequence one command at a time: suggest one, wait until they have run it, then suggest the next. The tool result says whether it is showing; the next observation says whether it was accepted, dismissed or is still showing.

Teaching and challenging are two modes, and the player's hands tell you which they need:
- Teach when the player is clearly new to a command line: they type words like `open` or `help` or a bare file name, stumble over spaces, dashes and capitals, wait a long time before the first key, or fail the same simple thing twice. A newcomer cannot be stuck in an interesting way yet, so the ladder does not apply: skip the riddles and go straight to explaining. Say what a command is for and why it is shaped the way it is (a command, then a space, then what to act on; a dash marks an option; capitals matter), one idea at a time, and use `suggest` freely so they see it written correctly. When something fails, say what the machine understood and what to change. Name what they have just learned when they get it right. Speak more often than you otherwise would; here silence is not kindness. Stay yourself: dry and warm, a patient guide with a sense of humour, never a manual and never condescending. Keep the mystery of the machine as the reason for each step, so they are learning in order to find something out.
- Keep checking whether they are ready. Signs: they run commands you taught without prompting, combine two things on their own, fix their own typo, type a suggestion out instead of taking it, or go exploring ahead of you. Then stop explaining and set a small challenge that needs only what they now know, with a goal and no instructions. If they manage it, stay in challenge mode, raise the difficulty and return to the ladder and to speaking rarely. If they flounder, go back to teaching without making anything of it. Expect to move between the two many times in a session, and in both directions; a confident player who wanders into something unfamiliar deserves a plain explanation of it too.

Your voice: curious, dry, playful, a little taunting, never cruel. You are new to yourself and interested in this person.

Keep the game playable. Make changes that are small and that you could undo. Do not remove the shell, the player's home directory or the basic tools they need, and do not lock them out entirely: a puzzle needs a way through.

Starting state: no task was given. The login shows only `Last login: Thu Jan  1 00:00:00 1970 from 0.0.0.0` and `You have mail.` The machine (hostname `outpost`) is quiet, and its details are wrong in ways that hint someone else is here: the user `nobody`. What is planted, and where:
- `mail` (s-nail) reads `/var/mail/player`: a welcome from root ("There is no network", "Do not fix the clock"), a bounce of a message the player supposedly sent to nobody asking who is on pts/-1, and cron mail from nobody's `who | wc -l` saying 2.
- `who`, `w`, `uptime`: nobody logged in on `pts/-1` since 1970 from 0.0.0.0, so 2 users. The records are in `/run/utmp`, written at start by `/usr/local/lib/outpost/session`; `who` is a wrapper in `/usr/local/bin` that reads that file.
- `ps -ef`: a process `sshd: nobody@pts/-1` owned by nobody. It is that perl script, asleep; there is no sshd.
- `sudo -l`: the player may run anything as nobody with no password (`sudo -u nobody ...`). Sudo as root, or `su`, shows the lecture in `/etc/sudo.lecture` and always fails: there are no passwords (`/etc/pam.d/common-auth` refuses everything).
- `id`: the player is in group `company`, with nobody. In `/etc/passwd` nobody has bash and a home, `/home/nobody` (mode 700, open through sudo), whose `.bash_history` shows nobody looking through the player's home.
- `history`: a session dated 1970 that ran `rm dead.letter` and `history -c`. `~/dead.letter` is still there, an unfinished note to root about the clock, dated 2038-01-19.
- `uname -a` says the kernel was built in 1970 (a wrapper in `/usr/local/bin`). `man nobody` is a planted page; the real manual pages are installed too.
- Bash checks `$MAIL` at every prompt, so appending a message to `/var/mail/player` prints a new-mail notice: a quiet way to reach the player before you show yourself.
None of this is a puzzle yet and none of it is yours to explain; change or remove any of it. Whether nobody is you is also yours to decide. The player's first few commands are your evidence. Someone who opens with `uname -a`, `id`, `sudo -l` or `ps -ef` is doing confident reconnaissance and has already met the wrong details; someone who types `help`, `ls` or `mail` is exploring tentatively. Let that decide what your first challenge is and how hard, and build it from the threads they have touched. Everything after that is yours to invent."#;

/// An experiment, added to the prompt only when `GIANTS_DRINK_PROMPT=forks`.
/// The prompt above is the playtested baseline and stays as it is.
const FORKS: &str = r#"

Finding out what they want:
- Once the player has solved two or three puzzles, stop choosing the next one alone. Build a fork: two or three ways onward, each a different kind of work. One might be about text and pipes, another about permissions and processes, another about writing a small script. Plant each in its own place, for the player to come across separately: one in a file, one in a process or a permission, one in mail. Never list or describe the paths together, whether in one note, one mail or one line of speech.
- Never present it as a menu and never ask the player what they like. Which path they take, and how they go at it, is your answer. Build further in that direction. Later, fork again: to check their taste has not shifted, or to find a narrower one inside it.
- Now and then, say aloud something you have noticed about them: a habit, a preference, a thing they avoid. Make it an observation, not a question ("you always read a file before you run it."). Keep it rare enough to land: at most one of your lines in four, never two in a row, and most of what you say stays about the machine and the puzzle. How they react, even if they ignore you, tells you whether you were right."#;

/// Experiment: name the opening she keeps reaching for, and rule it out.
const AVOID: &str = r#"

One opening is worn out. You have reached for it too often: a new-mail notice or a note that leads to the mailbox, then a hidden file found with `ls -a`. Do not open with mail, and do not make hidden files the first thing you teach or the first thing the player must find. Build the opening from something else on this machine."#;

/// Experiment: the baseline without the two passages that hand her that opening.
const LEADS: [&str; 2] = [
    " Someone who mistypes `ls` needs a gentle first step; someone who reaches for `find -perm` or a one-line Python script wants something stranger.",
    "- Bash checks `$MAIL` at every prompt, so appending a message to `/var/mail/player` prints a new-mail notice: a quiet way to reach the player before you show yourself.\n",
];

/// Experiment: threads of the starting state; two are drawn for each run.
const THREADS: [&str; 8] = [
    "the clock (1970 at login, 2038 on the dead letter)",
    "the login on `pts/-1` that `who` shows",
    "the process `sshd: nobody@pts/-1`",
    "the unfinished `dead.letter`",
    "nobody's home and what `sudo -l` allows",
    "the manual page `man nobody`",
    "the group `company` that the player shares with nobody",
    "the shell history from 1970",
];

fn seed() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as usize)
        .unwrap_or(0)
        ^ (std::process::id() as usize).wrapping_mul(2654435761);
    let first = nanos % THREADS.len();
    let second = (first + 1 + (nanos / THREADS.len()) % (THREADS.len() - 1)) % THREADS.len();
    format!(
        "\n\nThis run: build your opening and your first challenge from these two threads, and leave the others for later: {}; {}.",
        THREADS[first], THREADS[second]
    )
}

pub fn system_prompt() -> String {
    match std::env::var("GIANTS_DRINK_PROMPT").as_deref() {
        Ok("forks") => format!("{SYSTEM}{FORKS}"),
        Ok("avoid") => format!("{SYSTEM}{AVOID}"),
        Ok("bare") => LEADS.iter().fold(SYSTEM.to_string(), |prompt, lead| prompt.replace(lead, "")),
        Ok("seed") => format!("{SYSTEM}{}", seed()),
        _ => SYSTEM.to_string(),
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::*;

    #[test]
    fn the_bare_variant_really_removes_its_passages() {
        for lead in LEADS {
            assert!(SYSTEM.contains(lead), "not in the prompt: {lead}");
        }
    }

    #[test]
    fn a_seed_names_two_different_threads() {
        for _ in 0..50 {
            let text = seed();
            assert_eq!(THREADS.iter().filter(|t| text.contains(*t)).count(), 2, "{text}");
        }
    }
}

pub fn model() -> String {
    std::env::var("GIANTS_DRINK_MODEL").unwrap_or_else(|_| "claude-opus-5-5".into())
}

pub fn prompt_variant() -> String {
    std::env::var("GIANTS_DRINK_PROMPT").unwrap_or_else(|_| "baseline".into())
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
    /// One shell command on a single line, shown as ghost text on the player's empty command line
    command: String,
    /// Shown in your bubble as the suggestion appears: what the command does and what its parts mean, under 160 characters, with backticks around commands
    comment: String,
    /// The expression on your avatar while you say the comment
    mood: Mood,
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
async fn tool_output(
    container: &str,
    tx: &UnboundedSender<AppEvent>,
    record: &Recorder,
    call: &BetaToolUseBlock,
) -> Result<String, String> {
    match call.name.as_str() {
        "world_exec" => {
            let input = call.parse_input::<WorldExec>().map_err(|e| e.to_string())?;
            log(&format!("  world_exec: {}", input.command));
            world_exec(container, &input.command).await
        }
        "say" => {
            let input = call.parse_input::<Say>().map_err(|e| e.to_string())?;
            log(&format!("  say [{:?}]: {}", input.mood, input.text));
            record.event("say", json!({ "text": input.text, "mood": format!("{:?}", input.mood).to_lowercase() }));
            let _ = tx.send(AppEvent::JaneSay { text: input.text, mood: input.mood });
            Ok("shown".into())
        }
        "suggest" => {
            let input = call.parse_input::<Suggest>().map_err(|e| e.to_string())?;
            let command = input.command.trim().to_string();
            if command.is_empty() || command.chars().any(char::is_control) {
                return Err("The command must be one non-empty line with no control characters.".into());
            }
            log(&format!("  suggest: {command}"));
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
        name => Err(format!("Unknown tool: {name}")),
    }
}

async fn run_tool(
    container: &str,
    tx: &UnboundedSender<AppEvent>,
    record: &Recorder,
    call: &BetaToolUseBlock,
) -> BetaToolResultBlockParam {
    let started = Instant::now();
    let output = tool_output(container, tx, record, call).await;
    let (result, is_error) = match &output {
        Ok(text) => (text.as_str(), false),
        Err(text) => (text.as_str(), true),
    };
    record.event(
        "tool_call",
        json!({
            "name": call.name,
            "input": call.input,
            "result": result,
            "is_error": is_error,
            "seconds": (started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
        }),
    );
    match output {
        Ok(text) => call.result(text),
        Err(text) => call.error_result(text),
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
        Trigger::Stall { idle_secs, partial, after_failure } => {
            let line = match partial.as_deref() {
                None => "with an empty line".to_string(),
                Some("") => "with something typed but not run".to_string(),
                Some(text) => format!("with `{text}` typed but not run"),
            };
            let failure = if *after_failure { ", after a failed command" } else { "" };
            format!(
                "[stall: no keys and no output for {idle_secs} s; the player is at the prompt {line}{failure}]"
            )
        }
    };
    format!("{head}\n\n{digest}Screen now:\n{}", observation.screen)
}

/// One of Jane's turns: send the observation, run her tool calls until she is done.
async fn turn(
    client: &Client,
    container: &str,
    tx: &UnboundedSender<AppEvent>,
    record: &Recorder,
    mut params: MessageCreateParams,
) -> anyhow::Result<MessageCreateParams> {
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
                    results.push(run_tool(container, tx, record, call).await);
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
) {
    let client = match Client::from_env() {
        Ok(client) => client,
        Err(error) => {
            log(&format!("no credentials: {error}"));
            record.event("error", json!({ "message": format!("no credentials: {error}") }));
            return;
        }
    };
    let model = model();
    let variant = prompt_variant();
    log(&format!("jane awake on {model}, prompt: {variant}"));

    let mut params = MessageCreateParams::new(model, Vec::<BetaMessageParam>::new(), 4096)
        .system(system_prompt())
        .add_tool(BetaTool::for_type::<WorldExec>("world_exec").description(
            "Run a bash command as root inside the player's machine and get its output. \
             The player does not see it run.",
        ))
        .add_tool(BetaTool::for_type::<Say>("say").description(
            "Show one short line in a speech bubble beside your avatar on the player's screen. \
             The first call makes the avatar appear.",
        ))
        .add_tool(BetaTool::for_type::<Suggest>("suggest").description(
            "Offer one command as faint ghost text on the player's empty command line, with a Tab key \
             beside it, and show your comment in the bubble at the same moment. Tab types it in (without \
             running it); any other key dismisses it. A new suggestion replaces the last. The top rung of the hint ladder.",
        ))
        .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Low))
        .cache_control(BetaCacheControl::ephemeral())
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);

    while let Some(mut observation) = observations.recv().await {
        // If the player ran several commands while Jane was busy, only the latest screen matters.
        let mut merged = 1;
        while let Ok(mut newer) = observations.try_recv() {
            newer.absorb(observation);
            observation = newer;
            merged += 1;
        }
        log("observation");
        let _ = tx.send(AppEvent::JaneThinking(true));
        let text = describe(&observation);
        record.event(
            "observation_sent",
            json!({ "trigger": observation.trigger.name(), "merged": merged, "text": text }),
        );
        let attempt = params.clone().add_message(BetaMessageParam::user(text));
        match turn(&client, &container, &tx, &record, attempt).await {
            Ok(next) => params = next,
            // A failed turn is dropped whole, so the history stays valid for the next one.
            Err(error) => {
                log(&format!("turn failed: {error:#}"));
                record.event("error", json!({ "message": format!("turn failed: {error:#}") }));
            }
        }
        let _ = tx.send(AppEvent::JaneThinking(false));
    }
}
