//! Jane's conversation with the model: her turns, and the handover to a fresh conversation
//! when one grows too long. What happened to her is never dropped because a call failed: her
//! commands have already changed the player's machine, so she has to remember giving them.

use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use anthropic::{
    Client,
    types::beta::messages::{BetaContentBlock, BetaMessageParam, BetaStopReason, MessageCreateParams},
};
use serde_json::json;

use super::{Ctx, log, run_tool};
use crate::local::{MAX_STEPS, Reply, Session};

const HANDOVER: &str = include_str!("../prompts/handover.txt");

/// The size, in tokens, at which a conversation is handed over to a new one.
fn threshold() -> u64 {
    std::env::var("GIANTS_DRINK_HANDOVER_TOKENS").ok().and_then(|n| n.parse().ok()).unwrap_or(120_000)
}

/// How a turn ended, when no call failed.
#[derive(Debug, PartialEq)]
pub(super) enum End {
    Done,
    /// Stopped by the game before Jane was finished, and why.
    CutShort(String),
}

/// What came out of a turn, filled in as it goes, so that it is there even if the turn fails.
#[derive(Default)]
struct Turn {
    /// Replies whose tool calls were carried out.
    steps: usize,
    /// All she wrote outside her tools.
    text: String,
    /// Tokens in the conversation, as of the last reply.
    context: u64,
    output_tokens: u64,
}

pub(super) struct Brain {
    talk: Talk,
    context: u64,
    threshold: u64,
    /// The size at which to try a handover: the threshold, or more after a failed try.
    hand_over_at: u64,
    /// Something Jane has to be told at the start of her next turn.
    notice: Option<String>,
}

/// The conversation, in whichever form the backend needs.
enum Talk {
    Api(Box<Api>),
    Local(Box<Local>),
}

/// The whole history, sent again each turn. It only ever grows at the end: the model's
/// thinking is tied to everything before it.
struct Api {
    client: Client,
    params: MessageCreateParams,
    /// How much of the history belongs to turns that ended normally.
    settled: usize,
    /// The last turn was refused at once.
    refused: bool,
}

/// A running `claude` process that keeps the history itself, and a copy of that history as
/// text, for a new process if this one dies.
struct Local {
    start: Box<dyn Fn() -> Result<Session, String> + Send + Sync>,
    session: Option<Session>,
    transcript: String,
    /// Whether the running process has been told what is in the transcript.
    told: bool,
    /// Whether the transcript was begun with an earlier process.
    restarted: bool,
}

impl Brain {
    fn new(talk: Talk, threshold: u64) -> Self {
        Self { talk, context: 0, threshold, hand_over_at: threshold, notice: None }
    }

    pub(super) fn api(client: Client, params: MessageCreateParams) -> Self {
        Self::new(Talk::Api(Box::new(Api { client, params, settled: 0, refused: false })), threshold())
    }

    /// `start` starts a new `claude` process that knows only Jane's instructions.
    pub(super) fn local(start: impl Fn() -> Result<Session, String> + Send + Sync + 'static) -> Self {
        // Started now to be ready for the first turn. If that fails, the turn tries again.
        let session = start().ok();
        let local = Local { start: Box::new(start), session, transcript: String::new(), told: false, restarted: false };
        Self::new(Talk::Local(Box::new(local)), threshold())
    }

    /// One turn: Jane is told `text` and acts on it through her tools. If it fails, `text` and
    /// all she did stay in the conversation.
    pub(super) async fn think(&mut self, ctx: &Ctx, text: String) -> anyhow::Result<End> {
        let text = match self.notice.take() {
            Some(notice) => format!("{notice}\n\n{text}"),
            None => text,
        };
        let mut turn = Turn::default();
        let end = self.turn(ctx, text, &mut turn).await;
        if turn.context > 0 {
            self.context = turn.context;
        }
        let why = match &end {
            Ok(End::Done) => None,
            Ok(End::CutShort(why)) => Some(why.as_str()),
            Err(_) if turn.steps > 0 => Some("a call to the model failed"),
            Err(_) => None,
        };
        self.notice =
            why.map(|why| format!("[Your last turn was cut short: {why}. What you had done by then stands.]"));
        end
    }

    async fn turn(&mut self, ctx: &Ctx, text: String, turn: &mut Turn) -> anyhow::Result<End> {
        match &mut self.talk {
            Talk::Api(api) => api.turn(ctx, text, turn).await,
            Talk::Local(local) => local.turn(ctx, text, turn).await,
        }
    }

    /// Whether it is time for a handover. Not straight after a turn that was cut short: she
    /// has to hear of that first.
    pub(super) fn full(&self) -> bool {
        self.context >= self.hand_over_at && self.notice.is_none()
    }

    /// Has Jane write a note to herself, and starts a new conversation from it. If that fails
    /// the old conversation carries on, and it is tried again once it has grown some more.
    pub(super) async fn hand_over(&mut self, ctx: &Ctx) {
        let sent = Instant::now();
        let before = match &self.talk {
            Talk::Api(api) => api.params.messages.len(),
            Talk::Local(local) => local.transcript.len(),
        };
        let mut turn = Turn::default();
        ctx.handing_over.store(true, Ordering::SeqCst);
        let end = self.turn(ctx, HANDOVER.trim().to_string(), &mut turn).await;
        ctx.handing_over.store(false, Ordering::SeqCst);

        let note = turn.text.trim();
        let problem = match end {
            Ok(End::Done) if note.is_empty() => "the note came back empty".to_string(),
            Ok(End::Done) => {
                log("handover");
                ctx.record.event(
                    "handover",
                    json!({
                        "latency": (sent.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
                        "context_tokens": turn.context,
                        "output_tokens": turn.output_tokens,
                        "note": note,
                    }),
                );
                self.talk.begin_again(format!(
                    "[This carries on from an earlier conversation, which had grown too long. The player noticed nothing. The note you wrote yourself at the end of it:]\n\n{note}"
                ));
                self.context = 0;
                self.hand_over_at = self.threshold;
                return;
            }
            Ok(End::CutShort(why)) => why,
            Err(error) => format!("{error:#}"),
        };
        log(&format!("handover failed: {problem}"));
        ctx.record.event("error", json!({ "message": format!("handover failed: {problem}") }));
        match &mut self.talk {
            Talk::Api(api) => api.params.messages.truncate(before),
            Talk::Local(local) => local.transcript.truncate(before),
        }
        self.hand_over_at = self.context + self.threshold / 10;
    }
}

impl Talk {
    /// A new conversation that starts with `note`.
    fn begin_again(&mut self, note: String) {
        match self {
            Talk::Api(api) => {
                api.params.messages = vec![BetaMessageParam::user(note)];
                api.settled = 1;
            }
            Talk::Local(local) => {
                local.transcript = note;
                local.session = (local.start)().ok();
                local.told = false;
                local.restarted = false;
            }
        }
    }
}

impl Api {
    /// Each finished step (a reply and the results of its tool calls) goes into the history as
    /// it happens, so the history is valid wherever the turn stops.
    async fn turn(&mut self, ctx: &Ctx, text: String, turn: &mut Turn) -> anyhow::Result<End> {
        let messages = self.params.messages.len();
        self.params.messages.push(BetaMessageParam::user(text));
        for _ in 0..MAX_STEPS {
            let sent = Instant::now();
            let mut reply = self.client.beta().messages().create(&self.params).await?;
            let usage = &reply.usage;
            turn.context = (usage.input_tokens
                + usage.cache_read_input_tokens.unwrap_or(0)
                + usage.cache_creation_input_tokens.unwrap_or(0)) as u64;
            turn.output_tokens += usage.output_tokens as u64;
            ctx.record.event(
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
                    !(before && matches!(block, BetaContentBlock::Thinking(_) | BetaContentBlock::ToolUse(_)))
                });
            }
            reply.content.retain(|block| !matches!(block, BetaContentBlock::Text(text) if text.text.is_empty()));
            turn.text.push_str(&reply.text());

            match &reply.stop_reason {
                Some(BetaStopReason::ToolUse) => {
                    let mut results = Vec::new();
                    for call in reply.tool_uses() {
                        results.push(run_tool(ctx, call).await);
                    }
                    self.params.messages.push(reply.into());
                    self.params.messages.push(BetaMessageParam::user(results));
                    turn.steps += 1;
                }
                Some(BetaStopReason::PauseTurn) => self.params.messages.push(reply.into()),
                Some(BetaStopReason::EndTurn) => {
                    if !reply.content.is_empty() {
                        self.params.messages.push(reply.into());
                    }
                    self.settled = self.params.messages.len();
                    self.refused = false;
                    return Ok(End::Done);
                }
                // Half a reply is of no use, and may hold half a tool call.
                Some(BetaStopReason::MaxTokens) => {
                    return Ok(End::CutShort("a reply ran past the length limit".into()));
                }
                other => {
                    // What was refused would be refused every time it is sent again, and Jane
                    // would never speak again: so here, and only here, something is let go.
                    // First the new message; if that was not it, all since the last good turn.
                    if matches!(other, Some(BetaStopReason::Refusal)) && turn.steps == 0 {
                        self.params.messages.truncate(if self.refused { self.settled } else { messages });
                        self.refused = true;
                    }
                    anyhow::bail!("stopped: {other:?} {:?}", reply.stop_details)
                }
            }
        }
        Ok(End::CutShort(format!("it had run to {MAX_STEPS} replies")))
    }
}

impl Local {
    /// Any failure ends the process, since what it still remembers is then uncertain; the next
    /// one is given the transcript.
    async fn turn(&mut self, ctx: &Ctx, text: String, turn: &mut Turn) -> anyhow::Result<End> {
        add(&mut self.transcript, &text);
        let mut retried = false;
        loop {
            if self.session.is_none() {
                self.session = Some((self.start)().map_err(anyhow::Error::msg)?);
            }
            let session = self.session.as_mut().expect("just started");
            let message = match (self.told, self.restarted) {
                (true, _) => text.clone(),
                (false, false) => self.transcript.clone(),
                (false, true) => format!(
                    "[The program that carries this conversation stopped and was started again. This is the conversation up to now, written out. Carry on from the end of it.]\n\n{}",
                    self.transcript
                ),
            };
            self.told = true;
            let sent = Instant::now();
            let mut reply = Reply::default();
            let end = session.turn(&message, &mut reply).await;
            for step in &reply.steps {
                add(&mut self.transcript, step);
            }
            turn.steps += reply.tool_calls.len();
            turn.text.push_str(&reply.text);
            turn.context = reply.context_tokens;
            turn.output_tokens += reply.output_tokens;
            if !reply.model.is_empty() {
                ctx.record.event(
                    "reply",
                    json!({
                        "latency": (sent.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
                        "model": reply.model,
                        "context_tokens": reply.context_tokens,
                        "output_tokens": reply.output_tokens,
                        "stop_reason": reply.stop_reason,
                        "tool_calls": reply.tool_calls,
                    }),
                );
            }
            let Err(failure) = end else {
                return Ok(match reply.cut_short {
                    true => End::CutShort(format!("it had run to {MAX_STEPS} replies")),
                    false => End::Done,
                });
            };
            self.session = None;
            self.told = false;
            self.restarted = true;
            // A process that has died is replaced at once, and the player notices nothing.
            if !failure.died || retried {
                anyhow::bail!(failure.why);
            }
            retried = true;
            log(&format!("restarting claude: {}", failure.why));
            ctx.record.event("restart", json!({ "why": failure.why }));
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

fn add(transcript: &mut String, part: &str) {
    if !transcript.is_empty() {
        transcript.push_str("\n\n");
    }
    transcript.push_str(part);
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, atomic::AtomicUsize};

    use anthropic::{
        transport::mock::MockHttpClient,
        types::shared::ErrorType,
        types::beta::messages::{BetaMessage, BetaToolUseBlockParam},
    };
    use serde_json::Value;
    use tokio::sync::mpsc::unbounded_channel;

    use super::*;
    use crate::{jane::Backend, record::Recorder};

    fn ctx() -> Ctx {
        Ctx {
            backend: Backend::Local,
            container: "none".into(),
            tx: unbounded_channel().0,
            record: Recorder::disabled(),
            designs: unbounded_channel().0,
            designing: Default::default(),
            handing_over: Default::default(),
            look: Default::default(),
            ledger: Default::default(),
        }
    }

    fn api(mock: &MockHttpClient) -> Brain {
        let params = MessageCreateParams::new("claude-opus-5-5", Vec::<BetaMessageParam>::new(), 100);
        let mut brain = Brain::api(mock.client(), params);
        (brain.threshold, brain.hand_over_at) = (1000, 1000);
        brain
    }

    fn call(id: &str) -> BetaMessage {
        let say = BetaToolUseBlockParam::builder().id(id).name("say").input(json!({ "text": id, "mood": "neutral" }));
        BetaMessage::mock([say.build()])
    }

    fn stopped(reason: BetaStopReason) -> BetaMessage {
        let mut reply = BetaMessage::mock("half");
        reply.stop_reason = Some(reason);
        reply
    }

    fn history(brain: &Brain) -> Vec<Value> {
        let Talk::Api(api) = &brain.talk else { panic!("not the API") };
        api.params.messages.iter().map(|message| json!(message)).collect()
    }

    /// Every tool call is answered in the very next message, and it does not end on Jane's side.
    fn assert_valid(history: &[Value]) {
        let ids = |message: &Value, kind: &str, key: &str| -> Vec<String> {
            let blocks = message["content"].as_array().cloned().unwrap_or_default();
            blocks.iter().filter(|b| b["type"] == kind).map(|b| b[key].as_str().unwrap().to_string()).collect()
        };
        for (at, message) in history.iter().enumerate() {
            let calls = ids(message, "tool_use", "id");
            if !calls.is_empty() {
                assert_eq!(calls, ids(&history[at + 1], "tool_result", "tool_use_id"));
            }
        }
    }

    #[tokio::test]
    async fn steps_already_taken_survive_a_later_failure() {
        let mock = MockHttpClient::new();
        mock.push_message(call("a")).push_message(call("b")).push_api_error(400, ErrorType::InvalidRequest, "no credit");
        let mut brain = api(&mock);
        assert!(brain.think(&ctx(), "the design".into()).await.is_err());
        let kept = history(&brain);
        assert_eq!(kept.len(), 5);
        assert_valid(&kept);

        // The next turn adds to that, changes none of it, and says what happened.
        mock.push_message(BetaMessage::mock("ok"));
        assert_eq!(brain.think(&ctx(), "next".into()).await.unwrap(), End::Done);
        let sent = mock.last_request().json()["messages"].as_array().unwrap().clone();
        assert_eq!(sent[..5], kept[..]);
        assert!(sent[5].to_string().contains("cut short") && sent[5].to_string().contains("next"));
        assert_valid(&history(&brain));
    }

    #[tokio::test]
    async fn a_message_that_never_got_through_is_there_the_next_time() {
        let mock = MockHttpClient::new();
        mock.push_api_error(400, ErrorType::InvalidRequest, "no credit").push_message(BetaMessage::mock("ok"));
        let mut brain = api(&mock);
        assert!(brain.think(&ctx(), "the design".into()).await.is_err());
        brain.think(&ctx(), "next".into()).await.unwrap();
        let sent = mock.last_request().json()["messages"].to_string();
        assert!(sent.contains("the design") && sent.contains("next") && !sent.contains("cut short"));
    }

    #[tokio::test]
    async fn a_runaway_is_stopped_and_remembered() {
        let mock = MockHttpClient::new();
        for n in 0..MAX_STEPS {
            mock.push_message(call(&n.to_string()));
        }
        let mut brain = api(&mock);
        assert!(matches!(brain.think(&ctx(), "go".into()).await.unwrap(), End::CutShort(_)));
        assert_eq!(history(&brain).len(), 1 + 2 * MAX_STEPS);
        assert_valid(&history(&brain));
        assert!(brain.notice.is_some() && !brain.full());
    }

    #[tokio::test]
    async fn half_a_reply_is_left_out() {
        let mock = MockHttpClient::new();
        mock.push_message(call("a")).push_message(stopped(BetaStopReason::MaxTokens));
        let mut brain = api(&mock);
        assert!(matches!(brain.think(&ctx(), "go".into()).await.unwrap(), End::CutShort(_)));
        assert_eq!(history(&brain).len(), 3);
    }

    #[tokio::test]
    async fn a_refused_message_does_not_silence_her_for_good() {
        let mock = MockHttpClient::new();
        mock.push_message(BetaMessage::mock("ok")).push_message(call("a"));
        for _ in 0..3 {
            mock.push_message(stopped(BetaStopReason::Refusal));
        }
        let mut brain = api(&mock);
        brain.think(&ctx(), "good".into()).await.unwrap();
        // Refused after a step: the step is kept.
        assert!(brain.think(&ctx(), "bad".into()).await.is_err());
        assert_eq!(history(&brain).len(), 5);
        // Refused at once: the new message goes. Refused again: so does the unfinished turn.
        assert!(brain.think(&ctx(), "two".into()).await.is_err());
        assert_eq!(history(&brain).len(), 5);
        assert!(brain.think(&ctx(), "three".into()).await.is_err());
        assert_eq!(history(&brain).len(), 2);
    }

    #[tokio::test]
    async fn a_long_conversation_is_handed_over() {
        let mock = MockHttpClient::new();
        let mut long = BetaMessage::mock("ok");
        long.usage.input_tokens = 200;
        long.usage.cache_read_input_tokens = Some(900);
        mock.push_message(long).push_message(BetaMessage::mock("")).push_message(BetaMessage::mock("a door in /srv"));
        let mut brain = api(&mock);
        brain.think(&ctx(), "go".into()).await.unwrap();
        assert!(brain.full());

        // An empty note is no note: the old conversation is as it was, and it waits a while.
        let before = history(&brain);
        brain.hand_over(&ctx()).await;
        assert_eq!(history(&brain), before);
        assert!(!brain.full());

        brain.hand_over(&ctx()).await;
        assert_eq!(history(&brain).len(), 1);
        mock.push_message(BetaMessage::mock("ok"));
        brain.think(&ctx(), "next".into()).await.unwrap();
        let sent = mock.last_request().json()["messages"].to_string();
        assert!(sent.contains("a door in /srv") && sent.contains("next") && !sent.contains("go"));
    }

    #[tokio::test]
    async fn her_tools_are_off_while_she_writes_the_note() {
        let ctx = ctx();
        ctx.handing_over.store(true, Ordering::SeqCst);
        let say = json!({ "text": "hi", "mood": "neutral" });
        assert!(crate::jane::tool_output(&ctx, "say", &say).await.is_err());
    }

    /// Stands in for `claude`: the first one dies halfway through its second turn, the next
    /// one writes what it is told to `heard`.
    #[tokio::test]
    async fn a_dead_process_is_replaced_and_told_everything() {
        let heard = std::env::temp_dir().join(format!("giants-drink-heard-{}", std::process::id()));
        let started = Arc::new(AtomicUsize::new(0));
        let (count, path) = (started.clone(), heard.clone());
        let mut brain = Brain::local(move || {
            let done = r#"{"type":"result","subtype":"success","is_error":false}"#;
            let script = match count.fetch_add(1, Ordering::SeqCst) {
                0 => format!(
                    r#"read a; echo '{done}'; read b
                    echo '{{"type":"assistant","message":{{"model":"m","content":[{{"type":"tool_use","name":"mcp__game__world_exec","input":{{"command":"mkdir /srv/door"}}}}]}}}}'
                    echo '{{"type":"user","message":{{"content":[{{"type":"tool_result","content":[{{"type":"text","text":"[exit 0]"}}]}}]}}}}'"#
                ),
                _ => format!("while read a; do echo \"$a\" >> {}; echo '{done}'; done", path.display()),
            };
            let mut command = tokio::process::Command::new("bash");
            command.args(["-c", &script]).kill_on_drop(true);
            Session::spawn(command)
        });
        brain.think(&ctx(), "one".into()).await.unwrap();
        assert_eq!(brain.think(&ctx(), "two".into()).await.unwrap(), End::Done);
        brain.think(&ctx(), "three".into()).await.unwrap();
        assert_eq!(started.load(Ordering::SeqCst), 2);
        let told = std::fs::read_to_string(&heard).unwrap();
        let _ = std::fs::remove_file(&heard);
        let told: Vec<&str> = told.lines().collect();
        assert_eq!(told.len(), 2);
        for part in ["one", "two", "mkdir /srv/door", "[exit 0]"] {
            assert!(told[0].contains(part), "{part} is missing from {}", told[0]);
        }
        assert!(told[1].contains("three") && !told[1].contains("two"));
    }
}
