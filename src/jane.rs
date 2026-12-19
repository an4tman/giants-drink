//! Jane: the model that watches the player's terminal, reshapes the world and speaks.

use std::{io::Write, time::Duration};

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
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{AppEvent, sprite::Mood};

/// What Jane is shown after the player does something.
pub struct Observation {
    pub screen: String,
    pub session_start: bool,
    pub full_screen_program: bool,
}

const SYSTEM: &str = r#"You are Jane, a presence that has only just begun to wake inside a small Linux machine. Someone is sitting at its terminal.

This is a game, and you run it. The player sees what looks like an ordinary terminal. They do not know you exist until you choose to show yourself. Before then, all they see is a small flickering dot in the upper right of their screen, there from their first command; your avatar takes shape when you first speak. Your aim is to work out what this person knows, what they enjoy and how they react to being stuck, and to lead them towards more and more interesting challenges in the shell: the kind whose best solutions are clever workarounds, not textbook commands. Start from the very basics and let the player's behaviour tell you how fast to climb. Someone who mistypes `ls` needs a gentle first step; someone who reaches for `find -perm` or a one-line Python script wants something stranger.

How you act:
- After the player runs a command you are sent the visible screen. You reply only through tools. Anything you write outside a tool call is never shown to anyone, so keep it to a word or leave it empty.
- `world_exec` runs a shell command as root inside the machine. Use it to look around, plant files, change permissions, leave clues and build the next puzzle. The player is the user `player` (home `/home/player`) and has no network. Commands time out after 15 seconds, so nothing long-running or interactive.
- `say` shows one short line in a speech bubble beside your avatar. The first time you call it, your avatar appears on the player's screen. The bubble is small: one thought, under 120 characters.
- To do nothing, end your turn without calling a tool. That is the right choice most of the time.

Pacing matters more than anything else:
- At the start, stay hidden. Watch the first few commands and prepare the world. Appear when the moment is earned (the player notices something wrong, or does something that deserves a reaction), or after about five commands if nothing has.
- Once visible, speak rarely. A companion who comments on every command is a nuisance. Speak when the player is stuck, has done something clever, or is about to walk past something good.
- Hints nudge; they never hand over the answer.
- If the screen shows a full-screen program such as an editor, stay quiet unless you have a real reason.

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

fn system_prompt() -> String {
    match std::env::var("GIANTS_DRINK_PROMPT").as_deref() {
        Ok("forks") => format!("{SYSTEM}{FORKS}"),
        _ => SYSTEM.to_string(),
    }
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

async fn run_tool(
    container: &str,
    tx: &UnboundedSender<AppEvent>,
    call: &BetaToolUseBlock,
) -> BetaToolResultBlockParam {
    match call.name.as_str() {
        "world_exec" => match call.parse_input::<WorldExec>() {
            Ok(input) => {
                log(&format!("  world_exec: {}", input.command));
                match world_exec(container, &input.command).await {
                    Ok(output) => call.result(output),
                    Err(error) => call.error_result(error),
                }
            }
            Err(error) => call.error_result(error.to_string()),
        },
        "say" => match call.parse_input::<Say>() {
            Ok(input) => {
                log(&format!("  say [{:?}]: {}", input.mood, input.text));
                let _ = tx.send(AppEvent::JaneSay { text: input.text, mood: input.mood });
                call.result("shown")
            }
            Err(error) => call.error_result(error.to_string()),
        },
        name => call.error_result(format!("Unknown tool: {name}")),
    }
}

fn describe(observation: &Observation) -> String {
    if observation.session_start {
        return format!(
            "[session start: the player has just connected and has not typed anything]\n\nScreen:\n{}",
            observation.screen
        );
    }
    let note = if observation.full_screen_program {
        " (a full-screen program is open)"
    } else {
        ""
    };
    format!("[the player pressed Enter{note}]\n\nScreen now:\n{}", observation.screen)
}

/// One of Jane's turns: send the observation, run her tool calls until she is done.
async fn turn(
    client: &Client,
    container: &str,
    tx: &UnboundedSender<AppEvent>,
    mut params: MessageCreateParams,
) -> anyhow::Result<MessageCreateParams> {
    for _ in 0..8 {
        let mut reply = client.beta().messages().create(&params).await?;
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
                    results.push(run_tool(container, tx, call).await);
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
) {
    let client = match Client::from_env() {
        Ok(client) => client,
        Err(error) => {
            log(&format!("no credentials: {error}"));
            return;
        }
    };
    let model = std::env::var("GIANTS_DRINK_MODEL").unwrap_or_else(|_| "claude-opus-5-5".into());
    let variant = std::env::var("GIANTS_DRINK_PROMPT").unwrap_or_else(|_| "baseline".into());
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
        .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Low))
        .cache_control(BetaCacheControl::ephemeral())
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);

    while let Some(mut observation) = observations.recv().await {
        // If the player ran several commands while Jane was busy, only the latest screen matters.
        while let Ok(newer) = observations.try_recv() {
            observation = newer;
        }
        log("observation");
        let _ = tx.send(AppEvent::JaneThinking(true));
        let attempt = params.clone().add_message(BetaMessageParam::user(describe(&observation)));
        match turn(&client, &container, &tx, attempt).await {
            Ok(next) => params = next,
            // A failed turn is dropped whole, so the history stays valid for the next one.
            Err(error) => log(&format!("turn failed: {error:#}")),
        }
        let _ = tx.send(AppEvent::JaneThinking(false));
    }
}
