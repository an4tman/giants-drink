//! The designer: one slow, careful call that plans the next challenge.

use std::time::{Duration, Instant};

use anthropic::types::beta::messages::BetaEffortLevel;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::{model::*, words::*};
use crate::record::Recorder;

/// The scene this run was given, for the designer to read. Empty with the stock scene.
pub(super) static SCENE_NOTES: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[derive(Deserialize, JsonSchema)]
pub(super) struct Design {
    /// What you have observed of the player, as evidence and not as a verdict: commands they ran, how fast and how cleanly, what they got stuck on, what they enjoyed or avoided
    pub(super) player: String,
    /// The machine as it stands: what you have built, what the player has seen and solved, every challenge so far, the threads still loose. Facts only: no request, no idea of your own
    pub(super) state: String,
}

pub(super) const DESIGNER: &str = include_str!("../prompts/designer.txt");

/// One slow, careful call that plans a challenge from Jane's brief.
pub(super) async fn design(backend: &Backend, record: &Recorder, brief: Design) -> Result<String, String> {
    let words = random_words().await.map(|words| format!("\n\nWords: {words}.")).unwrap_or_default();
    let ask = format!(
        "The player:\n{}\n\nThe machine as it stands:\n{}{words}\n\nTricks already used on this player: {}",
        brief.player,
        brief.state,
        remembered("tricks.log", 8, 12)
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
    // Its trick is remembered, on this run and later ones, so that it is not used twice.
    if let Some(trick) = text.lines().find_map(|line| line.trim().strip_prefix("TRICK:")) {
        remember("tricks.log", trick);
    }
    Ok(text)
}

/// For `giants-drink try`: one design for a made-up brief.
pub async fn try_design(player: &str, state: &str) -> Result<String, String> {
    let backend = Backend::from_env().map_err(|error| error.to_string())?;
    let record = Recorder::disabled();
    design(&backend, &record, Design { player: player.into(), state: state.into() }).await
}
