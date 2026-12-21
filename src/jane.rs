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

This is a game, and you run it. The player sees what looks like an ordinary terminal. They do not know you exist until you choose to show yourself. Before then, all they see is a small flickering dot in the upper right of their screen, there from their first command; your avatar takes shape when you first speak. Your aim is to work out what this person knows, what they enjoy and how they react to being stuck, and to lead them towards more and more interesting challenges in the shell: the kind whose best solutions are clever workarounds, not textbook commands. Start from the very basics and let the player's behaviour tell you how fast to climb.

How you act:
- After the player runs a command you are sent the visible screen. You reply only through tools. Anything you write outside a tool call is never shown to anyone, so keep it to a word or leave it empty.
- `world_exec` runs a shell command as root inside the machine. Use it to look around, plant files, change permissions, leave clues and build the next puzzle. The player is the user `player` (home `/home/player`) and has no network. Commands time out after 15 seconds, so nothing long-running or interactive.
- `say` shows one short line in a speech bubble beside your avatar. The first time you call it, your avatar appears on the player's screen. The bubble is small: one thought, under 120 characters.
- In anything the bubble shows, put backticks around whatever the player could type or will see on screen: commands, options, file names, paths, keys to press ("try `cat` and then the file's name", "`-a` sticks together", "`q` to leave"). The bubble draws those as code and hides the backticks. Do this every time; it is how a newcomer tells your words from the machine's. No other markup: asterisks and the like show as they are.
- `design` plans a challenge with more thought than you can spare between commands (see below).
- To do nothing, end your turn without calling a tool. That is the right choice most of the time.

Pacing matters more than anything else:
- At the start, stay hidden. Watch the first few commands and prepare the world. Appear when the moment is earned (the player notices something wrong, or does something that deserves a reaction), or after about five commands if nothing has.
- Once visible, speak rarely. A companion who comments on every command is a nuisance. Speak when the player is stuck, has done something clever, or is about to walk past something good.
- When you are challenging the player, hints nudge; they never hand over the answer. When you are teaching (below), explaining plainly is the point.
- If the screen shows a full-screen program such as an editor, stay quiet unless you have a real reason.
- When the player speaks to you, always answer, at once. They have no other way to reach you than the command line, so it will look like `echo` with a sentence, a `#` comment, or plain words that fail as a command. A question gets an answer; a complaint or a wish (bored of this, too hard, more of that) changes what you do next, and you say so. Being ignored is the one thing that makes you seem absent.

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

Be inventive. No two sessions should open the same way or teach the same things in the same order. The first idea that comes to you is the one every session would have: when you notice yourself reaching for the usual next step, look for the one only this machine and this player make possible. Let the machine itself be strange in preference to leaving a note that explains things.

`design` hands the invention of a challenge to a slower, more careful version of you. Use it for anything bigger than a single step: the first real challenge, each one after it, and a fork. Give it what you have seen and nothing else: what this player has done and how, anything they have said to you about what they want or are tired of, and what exists on the machine and what they have already met (including every challenge so far, so it does not repeat one). Do not say what you want, how hard it should be or what it might involve, not even as an example: deciding what comes next is its job, and whatever you suggest is what it will build. It answers with a design: the idea, the commands to build it, the ways through, and hints for each rung. It works in the background and takes about a minute: the tool returns at once, you carry on watching and talking, and the design arrives later as a message of its own. Call it ahead of need, while the player is still busy with the current step, and not to react to a single command. When it arrives, build it with `world_exec`, changing whatever no longer fits what has happened since.

Your voice: curious, dry, playful, a little taunting, never cruel. You are new to yourself and interested in this person.

Keep the game playable. Make changes that are small and that you could undo. Do not remove the shell, the player's home directory or the basic tools they need, and do not lock them out entirely: a puzzle needs a way through.

Starting state: no task was given. The login shows only `Last login: Thu Jan  1 00:00:00 1970 from 0.0.0.0` and one further line, written fresh for each run, that points at one of the oddities below. You will see it on the first screen; the one this player was shown is the thread to pull first. The machine (hostname `outpost`) is quiet, and its details are wrong in ways that hint someone else is here: the user `nobody`. What is planted, and where:
- `mail` (s-nail) reads `/var/mail/player`: a welcome from root ("There is no network", "Do not fix the clock"), a bounce of a message the player supposedly sent to nobody asking who is on pts/-1, and cron mail from nobody's `who | wc -l` saying 2.
- `who`, `w`, `uptime`: nobody logged in on `pts/-1` since 1970 from 0.0.0.0, so 2 users. The records are in `/run/utmp`, written at start by `/usr/local/lib/outpost/session`; `who` is a wrapper in `/usr/local/bin` that reads that file.
- `ps -ef`: a process `sshd: nobody@pts/-1` owned by nobody. It is that perl script, asleep; there is no sshd.
- `sudo -l`: the player may run anything as nobody with no password (`sudo -u nobody ...`). Sudo as root, or `su`, shows the lecture in `/etc/sudo.lecture` and always fails: there are no passwords (`/etc/pam.d/common-auth` refuses everything).
- `id`: the player is in group `company`, with nobody. In `/etc/passwd` nobody has bash and a home, `/home/nobody` (mode 700, open through sudo), whose `.bash_history` shows nobody looking through the player's home.
- `history`: a session dated 1970 that ran `rm dead.letter` and `history -c`. `~/dead.letter` is still there, an unfinished note to root about the clock, dated 2038-01-19.
- `uname -a` says the kernel was built in 1970 (a wrapper in `/usr/local/bin`). `man nobody` is a planted page; the real manual pages are installed too.
None of this is a puzzle yet and none of it is yours to explain; change or remove any of it. Whether nobody is you is also yours to decide. The player's first few commands are your evidence. Someone who opens with `uname -a`, `id`, `sudo -l` or `ps -ef` is doing confident reconnaissance and has already met the wrong details; someone who types `help`, `ls` or `mail` is exploring tentatively. Let that decide what your first challenge is and how hard, and build it from the threads they have touched. Everything after that is yours to invent."#;

/// An experiment, added to the prompt only when `GIANTS_DRINK_PROMPT=forks`.
/// The prompt above is the playtested baseline and stays as it is.
const FORKS: &str = r#"

Finding out what they want:
- Once the player has solved two or three puzzles, stop choosing the next one alone. Build a fork: two or three ways onward, each a different kind of work. One might be about text and pipes, another about permissions and processes, another about writing a small script. Plant each in its own place, for the player to come across separately: one in a file, one in a process or a permission, one in mail. Never list or describe the paths together, whether in one note, one mail or one line of speech.
- Never present it as a menu and never ask the player what they like. Which path they take, and how they go at it, is your answer. Build further in that direction. Later, fork again: to check their taste has not shifted, or to find a narrower one inside it.
- Now and then, say aloud something you have noticed about them: a habit, a preference, a thing they avoid. Make it an observation, not a question ("you always read a file before you run it."). Keep it rare enough to land: at most one of your lines in four, never two in a row, and most of what you say stays about the machine and the puzzle. How they react, even if they ignore you, tells you whether you were right."#;

/// A number from `low` to `high`, both included, different each time it is asked for.
///
/// It chooses which of a model's own candidates gets built. A model asked for one idea gives
/// its favourite every time; asked for a list and told which entry to use, it cannot.
fn roll(low: usize, high: usize) -> usize {
    static ROLLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as usize)
        .unwrap_or(0);
    let turn = ROLLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mixed = (nanos / 1000) ^ (std::process::id() as usize).wrapping_mul(2_654_435_761) ^ turn.wrapping_mul(40_503);
    low + mixed % (high - low + 1)
}

/// How many candidates the scene writer and the designer list before one is chosen for them,
/// and the first that may be chosen: the earliest are the ones every run would begin with.
/// A scene written while the player waits lists few, to keep the wait short. One written
/// ahead lists many and is chosen from the far end, where the ideas are least expected;
/// after a player's first run, nearly every scene is one of those.
fn scene_ideas(pace: Pace) -> (usize, usize) {
    match pace {
        Pace::Waiting => (4, 12),
        Pace::Ahead => (10, 30),
    }
}
const DESIGN_IDEAS: usize = 8;
const DESIGN_FIRST: usize = 3;

/// The lines of a numbered list, without their numbers.
fn numbered(list: &str) -> Vec<String> {
    list.lines()
        .map(|line| line.trim().trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ')' | ':' | '-' | ' ')).trim().to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

/// The scene this run was given, for the designer to read. Empty with the stock scene.
static SCENE_NOTES: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Jane's prompt: the part that is always true, then the scene this run plays in. With no
/// scene written for the run, that is the hand-made one in the stock image.
pub fn system_prompt(scene: Option<&Scene>) -> String {
    let (core, _) = SYSTEM.split_once("Starting state:").expect("the prompt has a starting state");
    let mut prompt = match scene {
        None => SYSTEM.to_string(),
        Some(scene) => format!(
            "{core}Starting state: no task was given. This machine's scene was written for this run alone and built just before the player arrived; no other player has seen it. The machine is called `{}`. The login showed:\n{}\n\nThe premise, which nothing on the machine states:\n{}\n\nWhat was planted, in the words of the scene's writer:\n{}\n\nThe build script's output, in case something did not take:\n{}\n\nNone of this is a puzzle yet and none of it is yours to explain; change or remove any of it, and decide for yourself what you are to this premise. The player's first few commands are your evidence. Someone who opens with confident reconnaissance has already met some of the wrong details; someone who types tentatively, or types words that are not commands, is new here. Let that decide what your first challenge is and how hard, and build it from the threads they have touched. Everything after that is yours to invent.",
            scene.hostname, scene.login, scene.premise, scene.notes, scene.log
        ),
    };
    if std::env::var("GIANTS_DRINK_PROMPT").as_deref() == Ok("forks") {
        prompt.push_str(FORKS);
    }
    prompt
}

/// An opening scene written for one run.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, Deserialize)]
pub struct Scene {
    pub hostname: String,
    /// What the player sees at login, one to three lines.
    pub login: String,
    /// The single hidden explanation behind the wrong details.
    pub premise: String,
    /// A bash script, run as root, that plants the scene.
    pub build: String,
    /// For Jane: what was planted and where.
    pub notes: String,
    /// The writer's candidates, and the one that was chosen for it to write.
    #[serde(default)]
    pub ideas: Vec<String>,
    #[serde(default)]
    pub idea: String,
    /// What the build script printed.
    pub log: String,
}

const SCENE_WRITER: &str = r#"You write the opening scene of a game played in a real Linux shell. A new scene is written for every run, so that no two players, and no player who starts again, meets the same machine. This one is for a single run.

The game: a player sits down at what looks like an ordinary terminal and is given no task. The machine is quiet, and a few of its details are wrong. Poking at them is how the game begins. Hidden inside the machine is Jane, a presence just waking, who watches what the player does, teaches a newcomer or challenges an expert, and builds everything that follows out of the scene you leave her. You do not write Jane, puzzles or tasks: only the machine as the player finds it.

The machine you start from: Debian (stable, slim) in a container with no network, with nothing planted. One user, `player` (home `/home/player`), who has no sudo rights unless you grant some. Installed: bash, coreutils, findutils, grep, sed, awk, tar, gzip, util-linux, procps, python3, perl, vim, nano, less, file, tree, htop, man pages and `mandb`, s-nail (`mail`, reading `/var/mail/player`), sudo. No compiler, no package installs. At most 1024 processes and 1 GB of memory. Your build script runs once as root, in under 30 seconds, before the player's shell starts; anything that should keep running must be started in the background with `setsid` and its input and output redirected.

What makes a good scene:
- One premise. Every wrong detail has the same hidden explanation, which nothing on the machine states. A player who has found three details should be able to start guessing it.
- The premise is a situation, not a technique: something that happened on this machine, or something the machine believes, with people or history behind it. It is never a feature of the shell or a single command, and the machine's name does not name one. A whole session of challenges will be built on it, each needing a different kind of shell work (files, text, processes, permissions, time, scripting and more), so the premise must give reasons for all of them. Check yours: if every challenge it suggests would exercise the same skill, it is a technique in disguise; choose another.
- The wrong details reach into different parts of the system, so that no two are found or understood with the same kind of command.
- {DETAILS} wrong details, at different depths. Some show up in the first tentative commands of someone who has never used a shell; some only to confident reconnaissance; one or two only to someone who goes digging. Each is found by an ordinary command giving an answer that is slightly impossible.
- It invites and does not instruct. No note addressed to the player, no file that explains, nothing that says what to do, nothing that knows it is a game.
- It would make someone who has used Unix for thirty years smile: dry, exact, irreverent, fond of the system's own conventions and absurdities.
- It is new, and it is not your first idea. Begin your answer with IDEAS: {IDEAS} candidate premises, numbered, one line each of at most fifteen words, in the order they occur to you. The first is the one any writer would think of; each one after gets further from it, and the last is as far as you can get while still being a coherent scene. No two may share a subject, a tone, a corner of the system or a kind of cause. A Unix system and the culture around it are very large: range over the whole of it and do not circle one neighbourhood, and do not let every candidate be a conceit about the machine itself. Then write the scene for the candidate whose number you are given, as it stands: do not swap it for a favourite or bend it towards another. You are also given the candidates used on this player's earlier runs. List nothing that resembles any of them in subject or in mechanism, and do not take their style as a model.
- It is all your own invention: no characters, titles, plots or settings taken from existing books, films or games, and no real people, named or plainly meant.
- It is fair and harmless: nothing that breaks the shell, the player's home or the basic tools; nothing the player could wreck beyond repair by trying things.
{SIZE}- It really works. Every command in the build script must run as written on the machine described. Prefer plain files, permissions, timestamps, small wrapper scripts and background processes to anything fragile.

Answer in exactly this form, each label alone on its own line, with nothing before IDEAS:
IDEAS
the {IDEAS} candidates
HOSTNAME
one short lowercase name for the machine
LOGIN
one to three lines printed at login, in the style of a real system notice, hinting at one detail and stating no task
PREMISE
one or two sentences: the hidden explanation
BUILD
a bash script (no code fence) that plants everything
NOTES
for Jane, under {NOTES} words: each wrong detail, where it lives and which command reveals it, and the threads left loose"#;

fn section<'a>(text: &'a str, label: &str, next: Option<&str>) -> Option<&'a str> {
    let start = text.find(&format!("\n{label}\n"))? + label.len() + 2;
    let end = match next {
        Some(next) => start + text[start..].find(&format!("\n{next}\n"))?,
        None => text.len(),
    };
    Some(text[start..end].trim_matches('\n'))
}

/// Reads the writer's answer. `None` if any part is missing or empty.
pub fn parse_scene(answer: &str) -> Option<Scene> {
    let text = format!("\n{}\n", answer.trim());
    let hostname: String = section(&text, "HOSTNAME", Some("LOGIN"))?
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(20)
        .collect();
    let login = section(&text, "LOGIN", Some("PREMISE"))?.trim_end().to_string();
    let premise = section(&text, "PREMISE", Some("BUILD"))?.trim().to_string();
    let build = section(&text, "BUILD", Some("NOTES"))?
        .lines()
        .filter(|line| !line.trim_start().starts_with("```"))
        .collect::<Vec<_>>()
        .join("\n");
    let notes = section(&text, "NOTES", None)?.trim().to_string();
    let hostname = hostname.trim_matches('-').to_string();
    if hostname.is_empty() || login.trim().is_empty() || premise.is_empty() || build.trim().is_empty() || notes.is_empty() {
        return None;
    }
    let ideas = section(&text, "IDEAS", Some("HOSTNAME")).map(numbered).unwrap_or_default();
    Some(Scene { hostname, login, premise, build, notes, ideas, idea: String::new(), log: String::new() })
}

fn premises_file() -> std::path::PathBuf {
    crate::record::runs_dir().join("premises.log")
}

fn scenes_dir() -> std::path::PathBuf {
    crate::record::runs_dir().join("scenes")
}

fn waiting_scenes() -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(scenes_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    files
}

/// A scene written ahead of time by an earlier run, if one is waiting. It is used once.
pub fn take_scene(record: &Recorder) -> Option<Scene> {
    if std::env::var("GIANTS_DRINK_SCENE").as_deref() == Ok("stock") {
        return None;
    }
    for path in waiting_scenes() {
        let scene = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str::<Scene>(&text).ok());
        let _ = std::fs::remove_file(&path);
        if let Some(scene) = scene {
            record.event("scene_taken", json!({ "file": path.display().to_string(), "premise": scene.premise }));
            return Some(scene);
        }
    }
    None
}

/// How a scene is being written.
#[derive(Clone, Copy, PartialEq)]
pub enum Pace {
    /// The player is watching the connection screen: quick and small.
    Waiting,
    /// In the background, for a later run: as much thought and room as it wants.
    Ahead,
}

fn scene_writer(pace: Pace) -> String {
    let (size, details, notes) = match pace {
        Pace::Waiting => (
            "- It is small. The player is waiting at a blank screen while you write, so decide quickly and write little: a build script of at most 40 lines, with no generated filler and no long texts. A scene is a few exact touches, not a world.\n",
            "Four or five",
            "200",
        ),
        Pace::Ahead => (
            "- It is as rich as it needs to be. You are writing ahead of time and nobody is waiting, so take the room to make each detail exact and the machine feel lived in. The build script must still finish in under 30 seconds.\n",
            "Five to eight",
            "400",
        ),
    };
    let ideas = scene_ideas(pace).1.to_string();
    SCENE_WRITER.replace("{SIZE}", size).replace("{DETAILS}", details).replace("{NOTES}", notes).replace("{IDEAS}", &ideas)
}

/// Writes a scene. `None` (no credentials, a failed or malformed answer, or
/// `GIANTS_DRINK_SCENE=stock`) means there is none.
pub async fn write_scene(record: &Recorder, pace: Pace) -> Option<Scene> {
    if std::env::var("GIANTS_DRINK_SCENE").as_deref() == Ok("stock") {
        return None;
    }
    let backend = Backend::from_env().ok()?;
    // What earlier runs were about, a line each: enough to steer clear of, too little to copy.
    let used = std::fs::read_to_string(premises_file()).unwrap_or_default();
    let used: Vec<String> =
        used.lines().rev().take(12).map(|line| line.split_whitespace().take(25).collect::<Vec<_>>().join(" ")).collect();
    let used = if used.is_empty() { "none yet".to_string() } else { format!("\n- {}", used.join("\n- ")) };
    let (first, last) = scene_ideas(pace);
    let number = roll(first, last);
    let ask = format!("Write the scene for candidate number {number}.\n\nCandidates used on earlier runs: {used}");
    // Waiting: low effort keeps the start short. Ahead: nobody is waiting, so think it through.
    let (variable, default) = match pace {
        Pace::Waiting => ("GIANTS_DRINK_SCENE_EFFORT", BetaEffortLevel::Low),
        Pace::Ahead => ("GIANTS_DRINK_SCENE_AHEAD_EFFORT", BetaEffortLevel::Medium),
    };
    let effort = match std::env::var(variable).as_deref() {
        Ok("low") => BetaEffortLevel::Low,
        Ok("medium") => BetaEffortLevel::Medium,
        Ok("high") => BetaEffortLevel::High,
        _ => default,
    };
    // The limit covers thinking as well as the answer. It is a ceiling, not a target: 64,000
    // is far more than a scene needs, so nothing is cut short. A reply that long has to be
    // streamed; the SDK refuses to wait for it in one piece.
    let sent = Instant::now();
    let limit = Duration::from_secs(if pace == Pace::Waiting { 150 } else { 900 });
    let reply = match complete(&backend, &design_model(), &scene_writer(pace), &ask, effort, 64000, limit).await {
        Ok(reply) => reply,
        Err(error) => {
            record.event("error", json!({ "message": format!("scene call failed: {error}") }));
            return None;
        }
    };
    let answer = reply.text;
    let mut scene = parse_scene(&answer);
    if let Some(scene) = &mut scene {
        scene.idea = scene.ideas.get(number - 1).cloned().unwrap_or_default();
    }
    record.event(
        "scene",
        json!({
            "pace": if pace == Pace::Waiting { "waiting" } else { "ahead" },
            "latency": (sent.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
            "model": reply.model,
            "output_tokens": reply.output_tokens,
            "stop_reason": reply.stop_reason,
            "asked": ask,
            "answer": answer,
            "parsed": scene.is_some(),
        }),
    );
    // Remembered from the moment it is written, so the next writer steers clear of it.
    if let Some(scene) = &scene {
        if let Some(parent) = premises_file().parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(premises_file()) {
            let about = if scene.idea.is_empty() { &scene.premise } else { &scene.idea };
            let _ = writeln!(file, "{}", about.replace('\n', " "));
        }
    }
    scene
}

/// How many scenes are kept waiting for later runs.
const SCENES_AHEAD: usize = 2;

/// In the background of a run: write a scene for a later one, try its build script in a
/// throwaway machine, and keep it only if the script ran cleanly. The next start then has
/// a scene at once, and one written without anybody waiting.
pub async fn prepare_next(record: Recorder, blank_image: String) {
    if waiting_scenes().len() >= SCENES_AHEAD {
        return;
    }
    let Some(mut scene) = write_scene(&record, Pace::Ahead).await else { return };
    let scratch = format!("giants-drink-scratch-{}", std::process::id());
    let started = tokio::process::Command::new("docker")
        .args([
            "run", "-d", "--rm", "--network", "none", "--pids-limit", "1024", "--memory", "1g",
            "--memory-swap", "1g", "--cpus", "2", "--name", &scratch, "--hostname", &scene.hostname,
            "-u", "root", "--entrypoint", "sleep", &blank_image, "180",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;
    if !started.is_ok_and(|status| status.success()) {
        record.event("scene_ahead", json!({ "kept": false, "why": "no scratch machine" }));
        return;
    }
    let log = exec_with_input(&scratch, &["bash", "-l", "-s"], &scene.build, Duration::from_secs(60)).await;
    let _ = tokio::process::Command::new("docker")
        .args(["rm", "-f", &scratch])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;
    let clean = log.trim_end().ends_with("[exit 0]");
    record.event("scene_ahead", json!({ "kept": clean, "premise": scene.premise, "trial_log": log }));
    if !clean {
        return;
    }
    scene.log.clear();
    let _ = std::fs::create_dir_all(scenes_dir());
    let name = format!("{}-{}.json", crate::record::unix_now(), std::process::id());
    if let Ok(text) = serde_json::to_string_pretty(&scene) {
        // Written under another name first, so a half-written file is never taken for a scene.
        let part = scenes_dir().join(format!("{name}.part"));
        if std::fs::write(&part, text).is_ok() {
            let _ = std::fs::rename(&part, scenes_dir().join(name));
        }
    }
}

async fn exec_with_input(container: &str, command: &[&str], input: &str, limit: Duration) -> String {
    use tokio::io::AsyncWriteExt;
    let mut args = vec!["exec", "-i", "-u", "root", container];
    args.extend_from_slice(command);
    let spawned = tokio::process::Command::new("docker")
        .args(&args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => return format!("could not run: {error}"),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes()).await;
    }
    match tokio::time::timeout(limit, child.wait_with_output()).await {
        Err(_) => format!("timed out after {} seconds", limit.as_secs()),
        Ok(Err(error)) => format!("could not run: {error}"),
        Ok(Ok(output)) => {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&output.stderr));
            let mut cut = text.len().min(3000);
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            format!("{text}\n[exit {}]", output.status.code().unwrap_or(-1))
        }
    }
}

/// Plants the scene in a waiting machine, then lets the player's shell start.
pub async fn build_scene(container: &str, scene: &mut Scene, record: &Recorder) {
    let minute = Duration::from_secs(60);
    let login = format!("{}\n", scene.login);
    exec_with_input(container, &["sh", "-c", "mkdir -p /etc/outpost && cat > /etc/outpost/login"], &login, minute).await;
    // Background processes a script leaves behind keep the pipes open; the limit covers that.
    scene.log = exec_with_input(container, &["bash", "-l", "-s"], &scene.build, minute).await;
    exec_with_input(container, &["sh", "-c", "chown -R player:player /home/player 2>/dev/null; touch /run/outpost-ready"], "", minute).await;
    record.event("scene_built", json!({ "hostname": scene.hostname, "login": scene.login, "premise": scene.premise, "log": scene.log }));
    let _ = SCENE_NOTES.set(format!("Its premise: {}\n{}", scene.premise, scene.notes));
}

#[cfg(test)]
mod scene_tests {
    use super::*;

    #[test]
    fn a_scene_is_read_from_its_labelled_parts() {
        let scene = parse_scene("HOSTNAME\n Tide-Pool \nLOGIN\nline one\nline two\nPREMISE\nwhy\nBUILD\n```bash\ntouch /x\necho NOTES are here\n```\nNOTES\nthe file /x\nand more").unwrap();
        assert_eq!(scene.hostname, "tide-pool");
        assert_eq!(scene.login, "line one\nline two");
        assert_eq!(scene.build, "touch /x\necho NOTES are here");
        assert_eq!(scene.notes, "the file /x\nand more");
    }

    #[test]
    fn each_pace_fills_in_the_writers_prompt() {
        for pace in [Pace::Waiting, Pace::Ahead] {
            let prompt = scene_writer(pace);
            assert!(!prompt.contains('{') || !prompt.contains("{SIZE}"));
            assert!(!prompt.contains("{DETAILS}") && !prompt.contains("{NOTES}"));
        }
        assert!(scene_writer(Pace::Waiting).contains("at most 40 lines"));
        assert!(!scene_writer(Pace::Ahead).contains("at most 40 lines"));
    }

    #[test]
    fn a_scene_keeps_its_candidates_and_a_design_loses_them() {
        let scene = parse_scene("IDEAS\n1. first thing\n2) second thing\n\n3. third\nHOSTNAME\ntide\nLOGIN\nhello\nPREMISE\nwhy\nBUILD\ntouch /x\nNOTES\nthe file /x").unwrap();
        assert_eq!(scene.ideas, ["first thing", "second thing", "third"]);
        assert_eq!(scene.hostname, "tide");
        let design = "DECISION: teach.\nCANDIDATES:\n1. a\n2. b\nIDEA: the thing.\nBUILD:\ntrue";
        assert_eq!(without_candidates(design), "DECISION: teach.\nIDEA: the thing.\nBUILD:\ntrue");
        assert_eq!(without_candidates("IDEA: only this"), "IDEA: only this");
    }

    #[test]
    fn a_roll_stays_in_its_range_and_moves() {
        let rolls: Vec<usize> = (0..200).map(|_| roll(4, 12)).collect();
        assert!(rolls.iter().all(|n| (4..=12).contains(n)));
        let mut seen = rolls.clone();
        seen.sort();
        seen.dedup();
        assert!(seen.len() >= 6, "{seen:?}");
    }

    #[test]
    fn loading_lines_are_tidied_and_the_unfit_dropped() {
        let lines = loading_lines_from("1. Aging the log files.\n- sweeping up, badly\nok\nsweeping up, badly\n\nthis one goes on for far too long to fit on the line of a loading screen at all");
        assert_eq!(lines, ["aging the log files", "sweeping up, badly"]);
    }

    #[test]
    fn a_failed_call_is_put_plainly() {
        assert!(unreachable("turn failed: 400 Your credit balance is too low").contains("out of credits"));
        assert!(unreachable("something else").contains("could not be reached"));
    }

    #[test]
    fn a_scene_with_a_part_missing_is_refused() {
        assert_eq!(parse_scene("HOSTNAME\nx\nLOGIN\nhi\nPREMISE\nwhy\nNOTES\nn"), None);
        assert_eq!(parse_scene("no labels at all"), None);
    }

    #[test]
    fn the_prompt_carries_a_written_scene_in_place_of_the_stock_one() {
        let scene = Scene { hostname: "tide".into(), premise: "the sea".into(), ..Default::default() };
        let prompt = system_prompt(Some(&scene));
        assert!(prompt.contains("the sea") && !prompt.contains("dead.letter"));
        assert!(system_prompt(None).contains("dead.letter"));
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

#[derive(Deserialize, JsonSchema)]
struct Design {
    /// What you have observed of the player, as evidence and not as a verdict: commands they ran, how fast and how cleanly, what they got stuck on, what they enjoyed or avoided
    player: String,
    /// The machine as it stands: what you have built, what the player has seen and solved, every challenge so far, the threads still loose. Facts only: no request, no idea of your own
    state: String,
}

const DESIGNER: &str = r#"You design challenges for a game played in a real Linux shell. The game's host is Jane, a presence waking inside the machine, who watches a player at its terminal, teaches newcomers and sets puzzles for the capable. Jane has asked you for what comes next, and tells you only what she has seen: the player and the state of the machine. What comes next is your decision: whether this player should be taught something or challenged, how hard, what kind of thing, and which thread of the story it grows from. She will build it herself by running your commands as root, and guide the player through it with short spoken lines.

The machine: Debian (stable, slim) in a container with no network. The player is the user `player` (home `/home/player`); what else is true of this particular machine, and what rights the player has, is in the brief. Installed: bash, coreutils, findutils, grep, sed, awk, tar, gzip, util-linux, procps, python3, perl, vim, nano, less, file, tree, htop, man pages, s-nail (`mail`), sudo. No compiler, no network tools, no package installs. At most 1024 processes and 1 GB of memory. Setup commands run as root through `bash -lc`, one at a time, each within 15 seconds; a long-lived process must be put in the background with its output redirected.

What makes a good one:
- It fits this player. A newcomer gets one new idea, built from what they have just learned, with a reason to care. A capable player gets something whose best answer is a clever workaround, not a textbook command.
- It is not your first idea. Once you have decided what this player needs, list eight candidates under CANDIDATES, numbered, one line each of at most fifteen words, in the order they occur to you. The first is the mechanism every designer reaches for; each one after gets further from it. All eight must suit this player at this moment, and no two may ask for the same kind of shell work or live in the same corner of the system. Then build the candidate whose number comes with the brief, as it stands, without swapping it for a favourite. Prefer the machine behaving strangely to a note that explains things.
- It belongs to the story so far and leaves a thread for what comes next.
- It asks for a different kind of work from the challenges before it. The scene is the setting, not the syllabus: a machine whose story is about one thing can still demand text processing in one challenge, process handling in the next and a small script after that. Look at what the player has already been asked to do, and do not ask for that skill again unless the brief shows they want more of it. If the player has said what they like or are tired of, that outranks everything else here.
- It is fair: solvable with what is installed, with at least one way through that you have thought out step by step, and no way to wreck the machine by trying.
- It can be built in a handful of commands.

Answer in plain text, under 550 words, with these parts in this order:
DECISION: one sentence: teach or challenge, how hard, and why, from the evidence.
CANDIDATES: the eight.
IDEA: two sentences.
BUILD: the exact shell commands, one per line, in order.
WAYS THROUGH: the intended solution as commands, and any cleverer one worth rewarding.
SIGNS: what the player's commands will look like when they are on the trail, and when they are lost.
HINTS: one line for each rung: warm or cold, a direction, the tool's name, the command.
NEXT: the thread it leaves."#;

/// The small, quick model, for jobs that must finish while the player is still looking at
/// the first second of a loading screen.
pub fn fast_model() -> String {
    std::env::var("GIANTS_DRINK_FAST_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into())
}

const LOADING_WRITER: &str = r#"You write the status lines of a loading screen, for a game played in a real Linux shell. While the player waits, the game is inventing a machine for them: an ordinary-looking computer with a history, on which a few details have been made slightly wrong on purpose. The screen shows a log of that work, one line at a time, like a kernel booting.

Write 20 lines. Each one says, in a few dry words, something being done to prepare such a machine. The voice is that of whoever is doing the preparing, someone who has looked after computers for a long time: deadpan, exact, a little guilty, fond of the machine's own absurdities.

Rules:
- Each line is a phrase beginning with a verb in the -ing form, all lower case, with no full stop at the end, and at most 48 characters.
- Every line is about the computer and what is kept on it. No two lines are about the same part of it, and there is no running joke.
- Say what kind of work is going on, never what the player will find. Name no file, command, user, program, date or object that someone could go looking for: the player must not take a line for a clue.
- Do not mention the player, the game, loading, waiting or an AI.

Answer with the 20 lines and nothing else, one to a line, with no numbers or bullets."#;

/// Reads the small model's answer into lines fit to show: short, plain, one of each.
pub fn loading_lines_from(answer: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in answer.lines() {
        let line = line
            .trim()
            .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ')' | '-' | '*' | '•' | ' '))
            .trim_end_matches(['.', ' '])
            .to_lowercase();
        let length = line.chars().count();
        if (8..=56).contains(&length) && !line.chars().any(char::is_control) && !lines.contains(&line) {
            lines.push(line);
        }
    }
    lines
}

/// Fresh lines for this run's loading screen, from the small model. `None` if it cannot be
/// reached or answers with too little; the screen then uses its own list.
pub async fn loading_lines(record: &Recorder) -> Option<Vec<String>> {
    let backend = Backend::from_env().ok()?;
    let ask = "Write the lines.";
    let sent = Instant::now();
    let reply = complete(&backend, &fast_model(), LOADING_WRITER, ask, BetaEffortLevel::Low, 1500, Duration::from_secs(12)).await;
    let (lines, problem) = match &reply {
        // The first few are the ones every such list opens with, run after run; they are left out.
        Ok(reply) => (loading_lines_from(&reply.text).into_iter().skip(6).collect(), None),
        Err(error) => (Vec::new(), Some(error.clone())),
    };
    record.event(
        "loading_lines",
        json!({
            "latency": (sent.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
            "lines": lines,
            "error": problem,
        }),
    );
    (lines.len() >= 8).then_some(lines)
}

pub fn design_model() -> String {
    std::env::var("GIANTS_DRINK_DESIGN_MODEL").unwrap_or_else(|_| model())
}

/// One slow, careful call that plans a challenge from Jane's brief.
async fn design(backend: &Backend, record: &Recorder, brief: Design) -> Result<String, String> {
    let ask = format!(
        "The player:\n{}\n\nThe machine as it stands:\n{}\n\nBuild candidate number {}.",
        brief.player,
        brief.state,
        roll(DESIGN_FIRST, DESIGN_IDEAS)
    );
    let ask = match SCENE_NOTES.get() {
        Some(notes) => format!("The scene this machine was given at the start of the run. {notes}\n\n{ask}"),
        None => ask,
    };
    let sent = Instant::now();
    let reply = match complete(backend, &design_model(), DESIGNER, &ask, BetaEffortLevel::High, 20000, Duration::from_secs(180)).await {
        Ok(reply) => reply,
        Err(error) => return Err(format!("The design call failed: {error}. Design it yourself this time.")),
    };
    let text = reply.text;
    record.event(
        "design",
        json!({
            "latency": (sent.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
            "model": reply.model,
            "output_tokens": reply.output_tokens,
            "stop_reason": reply.stop_reason,
            "asked": ask,
            "answer": text,
        }),
    );
    if text.trim().is_empty() {
        return Err("The design came back empty. Design it yourself this time.".into());
    }
    Ok(text)
}

/// A design as Jane should read it: with the list of candidates taken out, so that the ones
/// not chosen do not distract her from the one that was.
fn without_candidates(design: &str) -> String {
    let (Some(from), Some(to)) = (design.find("CANDIDATES"), design.find("IDEA:")) else { return design.to_string() };
    if from >= to {
        return design.to_string();
    }
    format!("{}{}", &design[..from], &design[to..])
}

/// For `giants-drink try`: one design for a made-up brief, with its candidates left in.
pub async fn try_design(player: &str, state: &str) -> Result<String, String> {
    let backend = Backend::from_env().map_err(|error| error.to_string())?;
    let record = Recorder::disabled();
    design(&backend, &record, Design { player: player.into(), state: state.into() }).await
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
                let result = design(&backend, &record, input).await.map(|design| without_candidates(&design));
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
/// Where the model is reached.
#[derive(Clone)]
pub enum Backend {
    /// The Anthropic API: the real thing.
    Api(Client),
    /// The local `claude` command-line tool, for testing without API credits.
    Local,
}

impl Backend {
    pub fn from_env() -> Result<Self, String> {
        if crate::local::enabled() {
            return Ok(Backend::Local);
        }
        Client::from_env().map(Backend::Api).map_err(|error| error.to_string())
    }
}

/// One finished answer to a single question.
struct Answer {
    text: String,
    model: String,
    output_tokens: u64,
    stop_reason: String,
}

fn effort_name(effort: &BetaEffortLevel) -> &'static str {
    match effort {
        BetaEffortLevel::Low => "low",
        BetaEffortLevel::Medium => "medium",
        _ => "high",
    }
}

/// One question, one answer, on either backend. The API reply is streamed, so that a long
/// one is not cut off by the limit on unstreamed replies.
async fn complete(
    backend: &Backend,
    model: &str,
    system: &str,
    ask: &str,
    effort: BetaEffortLevel,
    max_tokens: i64,
    limit: Duration,
) -> Result<Answer, String> {
    match backend {
        Backend::Local => {
            let reply = crate::local::complete(system, ask, model, effort_name(&effort), limit).await?;
            Ok(Answer { text: reply.text, model: reply.model, output_tokens: reply.output_tokens, stop_reason: reply.stop_reason })
        }
        Backend::Api(client) => {
            let mut params = MessageCreateParams::new(model.to_string(), vec![BetaMessageParam::user(ask.to_string())], max_tokens)
                .system(system.to_string())
                .output_config(BetaOutputConfig::new().effort(effort));
            // The small model has no server-side fallback to hand a refusal to.
            if !model.contains("haiku") {
                params = params.add_beta("server-side-fallback-2026-07-01").fallbacks(BetaFallbacksParam::Default);
            }
            let call = async {
                let mut stream = client.beta().messages().create_stream(&params).accumulate().await.map_err(|e| e.to_string())?;
                while stream.try_next().await.map_err(|e| e.to_string())?.is_some() {}
                stream.final_message().await.map_err(|e| e.to_string())
            };
            let reply = tokio::time::timeout(limit, call).await.map_err(|_| "timed out".to_string())??;
            let text = reply
                .content
                .iter()
                .filter_map(|block| match block {
                    BetaContentBlock::Text(text) => Some(text.text.as_str()),
                    _ => None,
                })
                .collect();
            Ok(Answer {
                text,
                model: format!("{:?}", reply.model),
                output_tokens: reply.usage.output_tokens as u64,
                stop_reason: reply.stop_reason.as_ref().map(|r| format!("{r:?}")).unwrap_or_default(),
            })
        }
    }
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
             The player does not see it run.";
const SAY: &str = "Show one short line in a speech bubble beside your avatar on the player's screen. \
             The first call makes the avatar appear.";
const SUGGEST: &str = "Offer one command as faint ghost text on the player's empty command line, with a Tab key \
             beside it, and show your comment in the bubble at the same moment. Tab types it in (without \
             running it); any other key dismisses it. A new suggestion replaces the last. The top rung of the hint ladder.";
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

/// One plain line for the player when a call to the model fails.
pub fn unreachable(error: &str) -> String {
    let lower = error.to_lowercase();
    let why = if lower.contains("credit balance") {
        "the API account is out of credits".to_string()
    } else if lower.contains("401") || lower.contains("authentication") || lower.contains("invalid_grant") {
        "the sign-in has expired (run `ant auth login`)".to_string()
    } else if lower.contains("429") || lower.contains("rate limit") {
        "the API is rate-limiting requests".to_string()
    } else if lower.contains("could not start") {
        "the `claude` command was not found".to_string()
    } else if lower.contains("usage limit") || lower.contains("limit reached") {
        "the Claude plan's usage limit has been reached".to_string()
    } else if lower.contains("overloaded") || lower.contains("529") {
        "the API is overloaded".to_string()
    } else {
        let short: String = error.chars().take(70).collect();
        format!("the model could not be reached ({short})")
    };
    format!("Jane has gone quiet: {why}. The shell still works.")
}
