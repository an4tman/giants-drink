//! Jane's conversation with the model: her turns, and the handover to a fresh conversation
//! when one grows too long. What happened to her is never dropped because a call failed: her
//! commands have already changed the player's machine, so she has to remember giving them.
//! For the same reason it can be put away when the player leaves and taken up on the next visit.

use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use anthropic::{
    Client,
    types::beta::messages::{BetaContentBlock, BetaMessageParam, BetaStopReason, MessageCreateParams},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Ctx, log, memory::PAGE_INTRO, run_tool};
use crate::local::{MAX_STEPS, Reply, Session};

/// Leads in a conversation that is told to a new model or process as text.
const CARRIED: &str = "[The program that carries this conversation stopped and was started again. This is the conversation up to now, written out. Carry on from the end of it.]\n\n";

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

/// A conversation as it is put away between visits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Saved {
    talk: SavedTalk,
    notice: Option<String>,
}

#[allow(clippy::large_enum_variant)] // One is made at a time, to be written or read and then dropped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "form", rename_all = "lowercase")]
enum SavedTalk {
    /// All that was sent to the API and all that came back, untouched. The model's thinking is
    /// bound to exactly this and no other beginning.
    Exact {
        model: Value,
        system: Value,
        tools: Value,
        messages: Vec<Value>,
    },
    Written {
        text: String,
    },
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
    /// Her prompt as it would be written now, for a conversation that begins now.
    system: Box<dyn Fn() -> String + Send + Sync>,
    /// The history is from an earlier visit, and the API has not yet accepted it.
    replayed: bool,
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
    /// The answer that is coming in. Kept here so that it is not lost with a turn that is dropped.
    reply: Reply,
    /// Whether the running process has been told what is in the transcript.
    told: bool,
    /// Whether the transcript was begun with an earlier process.
    restarted: bool,
}

impl Brain {
    fn new(talk: Talk, threshold: u64) -> Self {
        Self { talk, context: 0, threshold, hand_over_at: threshold, notice: None }
    }

    /// `system` writes her prompt; it is asked again for each new conversation.
    pub(super) fn api(client: Client, params: MessageCreateParams, system: impl Fn() -> String + Send + Sync + 'static) -> Self {
        let params = params.system(system());
        let api = Api { client, params, system: Box::new(system), replayed: false, settled: 0, refused: false };
        Self::new(Talk::Api(Box::new(api)), threshold())
    }

    /// `start` starts a new `claude` process that knows only Jane's instructions, as they are now.
    pub(super) fn local(start: impl Fn() -> Result<Session, String> + Send + Sync + 'static) -> Self {
        // Started now to be ready for the first turn. If that fails, the turn tries again.
        let session = start().ok();
        let local =
            Local { start: Box::new(start), session, transcript: String::new(), reply: Reply::default(), told: false, restarted: false };
        Self::new(Talk::Local(Box::new(local)), threshold())
    }

    /// The conversation as it stands, also in the middle of a turn.
    pub(super) fn saved(&self) -> Saved {
        let talk = match &self.talk {
            Talk::Api(api) => {
                let sent = json!(api.params);
                SavedTalk::Exact {
                    model: sent["model"].clone(),
                    system: sent["system"].clone(),
                    tools: sent["tools"].clone(),
                    messages: api.params.messages.iter().map(|message| json!(message)).collect(),
                }
            }
            Talk::Local(local) => {
                let mut text = local.transcript.clone();
                for step in &local.reply.steps {
                    add(&mut text, step);
                }
                SavedTalk::Written { text }
            }
        };
        Saved { talk, notice: self.notice.clone() }
    }

    /// Takes up a conversation from an earlier visit. It goes on word for word if nothing before
    /// it has changed since: the backend, the model, the tools, or the game's part of the prompt.
    /// Otherwise it is told as text. Returns whether it goes on word for word.
    pub(super) fn take_up(&mut self, saved: Saved) -> bool {
        self.notice = saved.notice;
        match (&mut self.talk, saved.talk) {
            (Talk::Api(api), SavedTalk::Exact { model, system, tools, messages }) => {
                let now = json!(api.params);
                let same = model == now["model"] && tools == now["tools"] && games_part(&system) == games_part(&now["system"]);
                if same && let Some(system) = system.as_str() {
                    api.params = api.params.clone().system(system);
                    api.params.messages = messages.into_iter().map(BetaMessageParam::from_raw).collect();
                    api.settled = api.params.messages.len();
                    api.replayed = true;
                    return true;
                }
                api.begin_with(format!("{CARRIED}{}", written_out(&messages)));
            }
            (Talk::Api(api), SavedTalk::Written { text }) => api.begin_with(format!("{CARRIED}{text}")),
            (Talk::Local(local), talk) => {
                local.transcript = match talk {
                    SavedTalk::Exact { messages, .. } => written_out(&messages),
                    SavedTalk::Written { text } => text,
                };
                (local.told, local.restarted) = (false, true);
            }
        }
        false
    }

    /// Something for Jane to be told at the start of her next turn.
    pub(super) fn mention(&mut self, text: String) {
        self.notice = Some(match self.notice.take() {
            Some(notice) => format!("{notice}\n\n{text}"),
            None => text,
        });
    }

    /// The player left in the middle of a turn, which has been dropped.
    pub(super) fn cut_off(&mut self) {
        self.notice = Some("[Your last turn was cut short: the player left. What you had done by then stands.]".into());
    }

    /// Adds something to the conversation that Jane is given no turn to answer.
    pub(super) fn overhear(&mut self, text: String) {
        match &mut self.talk {
            Talk::Api(api) => api.params.messages.push(BetaMessageParam::user(text)),
            Talk::Local(local) => {
                for step in std::mem::take(&mut local.reply).steps {
                    add(&mut local.transcript, &step);
                }
                add(&mut local.transcript, &text);
            }
        }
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
        self.notice = why.map(|why| format!("[Your last turn was cut short: {why}. What you had done by then stands.]"));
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

/// The part of her prompt that comes from the game and not from the page about the player.
fn games_part(system: &Value) -> Option<&str> {
    system.as_str()?.split_once(PAGE_INTRO).map(|(game, _)| game)
}

/// A history as text, in the words `local.rs` uses. Her thinking is left out: it is of no use
/// outside the conversation it was thought in.
fn written_out(messages: &[Value]) -> String {
    let mut text = String::new();
    for message in messages {
        let hers = message["role"] == "assistant";
        let content = &message["content"];
        let whole = content.as_str().map(|text| vec![json!({ "type": "text", "text": text })]);
        for block in whole.as_ref().or(content.as_array()).into_iter().flatten() {
            match block["type"].as_str() {
                Some("text") => {
                    let said = block["text"].as_str().unwrap_or_default();
                    let said = said.strip_prefix(CARRIED).unwrap_or(said);
                    if hers { add(&mut text, &format!("[You wrote: {said}]")) } else { add(&mut text, said) }
                }
                Some("tool_use") => {
                    add(&mut text, &format!("[You called `{}` with {}]", block["name"].as_str().unwrap_or("?"), block["input"]));
                }
                Some("tool_result") => {
                    let result = &block["content"];
                    let parts = result.as_array().into_iter().flatten().filter_map(|part| part["text"].as_str());
                    let result = result.as_str().map(str::to_string).unwrap_or_else(|| parts.collect());
                    add(&mut text, &format!("[The answer: {result}]"));
                }
                _ => {}
            }
        }
    }
    text
}

impl Talk {
    /// A new conversation that starts with `note`.
    fn begin_again(&mut self, note: String) {
        match self {
            Talk::Api(api) => api.begin_with(note),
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
    fn begin_with(&mut self, text: String) {
        self.params = self.params.clone().system((self.system)());
        self.params.messages = vec![BetaMessageParam::user(text)];
        self.settled = 1;
        self.replayed = false;
    }

    /// Each finished step (a reply and the results of its tool calls) goes into the history as
    /// it happens, so the history is valid wherever the turn stops.
    async fn turn(&mut self, ctx: &Ctx, text: String, turn: &mut Turn) -> anyhow::Result<End> {
        let messages = self.params.messages.len();
        self.params.messages.push(BetaMessageParam::user(text));
        for _ in 0..MAX_STEPS {
            let sent = Instant::now();
            let mut reply = match self.client.beta().messages().create(&self.params).await {
                Ok(reply) => reply,
                // A saved history that the API will not take would be refused every time, so it
                // is told as text instead.
                Err(error) if self.replayed && bound_elsewhere(&error.to_string()) => {
                    log(&format!("the saved conversation was refused: {error}"));
                    ctx.record.event("retold", json!({ "why": error.to_string() }));
                    let messages: Vec<Value> = self.params.messages.iter().map(|message| json!(message)).collect();
                    self.begin_with(format!("{CARRIED}{}", written_out(&messages)));
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            self.replayed = false;
            let usage = &reply.usage;
            turn.context =
                (usage.input_tokens + usage.cache_read_input_tokens.unwrap_or(0) + usage.cache_creation_input_tokens.unwrap_or(0)) as u64;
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

/// Whether an error is about the thinking in the history and not about anything else.
fn bound_elsewhere(error: &str) -> bool {
    let error = error.to_lowercase();
    ["thinking", "signature", "different conversation"].iter().any(|sign| error.contains(sign))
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
                (false, true) => format!("{CARRIED}{}", self.transcript),
            };
            self.told = true;
            let sent = Instant::now();
            self.reply = Reply::default();
            let end = session.turn(&message, &mut self.reply).await;
            let reply = std::mem::take(&mut self.reply);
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
        types::beta::messages::{BetaMessage, BetaToolUseBlockParam},
        types::shared::ErrorType,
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
        let mut brain = Brain::api(mock.client(), params, || prompt("rules"));
        (brain.threshold, brain.hand_over_at) = (1000, 1000);
        brain
    }

    fn prompt(rules: &str) -> String {
        format!("{rules}\n\n{PAGE_INTRO}\nlikes awk")
    }

    /// As on a new visit: through text and back.
    fn put_away(brain: &Brain) -> Saved {
        serde_json::from_str(&serde_json::to_string(&brain.saved()).unwrap()).unwrap()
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

    /// A reply that thinks, with a field and a block this program knows nothing of.
    fn thoughtful() -> BetaMessage {
        serde_json::from_value(json!({
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
            "stop_reason": "end_turn", "stop_sequence": null, "usage": { "input_tokens": 1, "output_tokens": 1 },
            "content": [
                { "type": "thinking", "thinking": "", "signature": "c2ln+/=" },
                { "type": "something_new", "data": [1, { "b": null }] },
                { "type": "text", "text": "mm", "citations": null },
            ],
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn an_unchanged_conversation_goes_on_word_for_word() {
        let mock = MockHttpClient::new();
        mock.push_message(call("a")).push_message(thoughtful()).push_message(BetaMessage::mock("ok")).push_message(BetaMessage::mock("ok"));
        let mut brain = api(&mock);
        brain.think(&ctx(), "one".into()).await.unwrap();
        brain.think(&ctx(), "two".into()).await.unwrap();
        let before = mock.last_request().json();

        // Since then she has rewritten her page, which is no change of the game's.
        let params = MessageCreateParams::new("claude-opus-5-5", Vec::<BetaMessageParam>::new(), 100);
        let mut later = Brain::api(mock.client(), params, || prompt("rules").replace("awk", "sed"));
        assert!(later.take_up(put_away(&brain)));
        later.mention("you were away".into());
        later.think(&ctx(), "three".into()).await.unwrap();
        let after = mock.last_request().json();
        assert_eq!(after["system"], before["system"]);
        assert_eq!(after["tools"], before["tools"]);
        let (sent, now) = (before["messages"].as_array().unwrap(), after["messages"].as_array().unwrap());
        assert_eq!(now[..sent.len()], sent[..]);
        assert!(now[3].to_string().contains("c2ln+/=") && now[3].to_string().contains("something_new"), "{}", now[3]);
        assert_eq!(now.len(), sent.len() + 2);
        let last = now.last().unwrap().to_string();
        assert!(last.contains("you were away") && last.contains("three"));
    }

    #[tokio::test]
    async fn a_changed_game_is_told_the_conversation_as_text() {
        let mock = MockHttpClient::new();
        mock.push_message(call("a")).push_message(thoughtful());
        let mut brain = api(&mock);
        brain.think(&ctx(), "one".into()).await.unwrap();
        let saved = put_away(&brain);

        for (model, rules) in [("claude-opus-5-5", "other rules"), ("claude-opus-5-6", "rules")] {
            mock.push_message(BetaMessage::mock("ok"));
            let params = MessageCreateParams::new(model, Vec::<BetaMessageParam>::new(), 100);
            let mut later = Brain::api(mock.client(), params, move || prompt(rules));
            assert!(!later.take_up(saved.clone()));
            later.think(&ctx(), "two".into()).await.unwrap();
            let sent = mock.last_request().json();
            assert!(sent["system"].as_str().unwrap().starts_with(rules));
            let messages = sent["messages"].as_array().unwrap();
            assert_eq!(messages.len(), 2);
            let told = messages[0].to_string();
            for part in ["This is the conversation up to now", "one", "You called `say`", "The answer: shown", "You wrote: mm"] {
                assert!(told.contains(part), "{part} is missing from {told}");
            }
            assert!(!told.contains("c2ln"));
            // Told a second time, it is not wrapped a second time.
            assert_eq!(written_out(put_away_messages(&later).as_slice()).matches("up to now").count(), 0);
        }
    }

    fn put_away_messages(brain: &Brain) -> Vec<Value> {
        let SavedTalk::Exact { messages, .. } = put_away(brain).talk else { panic!("not the API") };
        messages
    }

    #[tokio::test]
    async fn a_saved_conversation_the_api_refuses_is_told_as_text() {
        let mock = MockHttpClient::new();
        mock.push_message(thoughtful());
        let mut brain = api(&mock);
        brain.think(&ctx(), "one".into()).await.unwrap();
        let mut later = api(&mock);
        assert!(later.take_up(put_away(&brain)));
        mock.push_api_error(400, ErrorType::InvalidRequest, "messages.1.content.0: `thinking` block is bound to a different conversation");
        mock.push_message(BetaMessage::mock("ok"));
        assert_eq!(later.think(&ctx(), "two".into()).await.unwrap(), End::Done);
        let sent = mock.last_request().json()["messages"].to_string();
        assert!(sent.contains("up to now") && sent.contains("one") && sent.contains("two") && !sent.contains("c2ln"));
        // Any other error leaves the history as it is.
        let mut later = api(&mock);
        later.take_up(put_away(&brain));
        mock.push_api_error(400, ErrorType::InvalidRequest, "Your credit balance is too low");
        assert!(later.think(&ctx(), "two".into()).await.is_err());
        assert_eq!(history(&later).len(), 3);
    }

    #[tokio::test]
    async fn a_conversation_changes_backends_as_text() {
        let mock = MockHttpClient::new();
        mock.push_message(call("a")).push_message(BetaMessage::mock("ok"));
        let mut brain = api(&mock);
        brain.think(&ctx(), "one".into()).await.unwrap();
        let mut local = Brain::local(|| Err("not started".into()));
        assert!(!local.take_up(put_away(&brain)));
        let Talk::Local(talk) = &local.talk else { panic!("not local") };
        assert!(talk.restarted && talk.transcript.contains("You called `say`"));
        // And back again.
        let mut api = api(&mock);
        assert!(!api.take_up(put_away(&local)));
        assert!(history(&api)[0].to_string().contains("You called `say`"));
    }

    #[tokio::test]
    async fn a_turn_cut_off_by_leaving_keeps_what_was_done() {
        // Does one thing and is then never heard of again.
        let mut brain = Brain::local(|| {
            let mut command = tokio::process::Command::new("bash");
            command.args(["-c", r#"read a
                echo '{"type":"assistant","message":{"model":"m","content":[{"type":"tool_use","name":"mcp__jane__world_exec","input":{"command":"mkdir /srv/door"}}]}}'
                sleep 60"#]).kill_on_drop(true);
            Session::spawn(command)
        });
        let left = tokio::time::timeout(Duration::from_millis(500), brain.think(&ctx(), "one".into())).await;
        assert!(left.is_err());
        brain.cut_off();
        brain.overhear("exit".into());
        let mut later = Brain::local(|| Err("not started".into()));
        later.take_up(put_away(&brain));
        let Talk::Local(talk) = &later.talk else { panic!("not local") };
        let at = |part: &str| talk.transcript.find(part).unwrap_or_else(|| panic!("no {part}"));
        assert!(at("one") < at("mkdir /srv/door") && at("mkdir /srv/door") < at("exit"));
        assert!(later.notice.unwrap().contains("the player left"));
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
