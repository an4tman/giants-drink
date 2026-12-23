//! The designer: one slow, careful call that plans the next challenge.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use anthropic::types::beta::messages::BetaEffortLevel;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::{memory::*, model::*, words::*};
use crate::record::Recorder;

/// The scene this machine was given, for the designer to read. Empty with the stock scene.
pub(super) static SCENE_NOTES: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[derive(Deserialize, JsonSchema)]
pub(super) struct Design {
    /// What you have observed of the player this session, as evidence and not as a verdict: commands they ran, how fast and how cleanly, what they got stuck on, what they enjoyed or avoided. Your page about them is added for you
    pub(super) player: String,
    /// The machine as it stands: what you have built, what the player has seen, what they can now do or reach that they could not before, the threads still loose. Your `progress` record is added for you. Facts only: no request, no idea of your own
    pub(super) state: String,
}

pub(super) const DESIGNER: &str = include_str!("../prompts/designer.txt");

/// What follows `label` on its line, and with `rest` everything after that line too.
fn labelled(text: &str, label: &str, rest: bool) -> Option<String> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        // Asked for plain text, the model still sometimes sets a label in bold.
        if let Some(found) = line.trim_start_matches([' ', '*', '#']).strip_prefix(label) {
            let from = at + line.len() - found.len();
            let part = if rest { &text[from..] } else { found };
            return Some(part.replace('*', "").split_whitespace().collect::<Vec<_>>().join(" "));
        }
        at += line.len();
    }
    None
}

/// Reads what the ledger keeps out of a design. Without a readable `PLACE` line it counts as
/// one that deepens: the only place that neither starts nor ends anything.
fn plan_of(design: &str) -> Plan {
    let line = labelled(design, "PLACE:", false).unwrap_or_default();
    let line = line.trim_start_matches('`');
    let (word, rest) = line.split_at(line.find(|c: char| !c.is_alphabetic()).unwrap_or(line.len()));
    let (place, question) = match word.to_lowercase().as_str() {
        "opens" => (Place::Opens, rest),
        "deepens" => (Place::Deepens, rest),
        "turns" => (Place::Turns, rest),
        _ => (Place::Deepens, line),
    };
    Plan {
        place,
        question: question.trim_start_matches(|c: char| !c.is_alphanumeric()).to_string(),
        next: labelled(design, "NEXT:", true).unwrap_or_default().split(' ').take(80).collect::<Vec<_>>().join(" "),
    }
}

/// One slow, careful call that plans a challenge from Jane's brief, her page on the player and
/// the machine's ledger. The ledger is told what was designed.
pub(super) async fn design(backend: &Backend, record: &Recorder, ledger: &Mutex<Ledger>, brief: Design) -> Result<String, String> {
    let words = random_words().await.map(|words| format!("\n\nWords: {words}.")).unwrap_or_default();
    let ask = format!(
        "Jane's page about the player from earlier visits:\n{}\n\nThe player today:\n{}\n\nThe machine as it stands:\n{}\n\nChallenges on this machine so far:\n{}{words}\n\nTricks already used on this player: {}",
        page().unwrap_or_else(|| "none yet".into()),
        brief.player,
        brief.state,
        ledger.lock().unwrap().story(),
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
    if let Some(trick) = labelled(&text, "TRICK:", false) {
        remember("tricks.log", &trick);
    }
    ledger.lock().unwrap().designed(plan_of(&text));
    Ok(text)
}

/// Rebuilds a ledger from a run's `events.jsonl`: its designs and its challenge reports.
fn ledger_from(events: &str) -> Ledger {
    let mut ledger = Ledger::default();
    for event in events.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok()) {
        match event["type"].as_str() {
            Some("design") => ledger.designed(plan_of(event["answer"].as_str().unwrap_or_default())),
            Some("challenge") => {
                let report = json!({ "name": event["name"], "outcome": event["action"], "how": event["how"] });
                if let Ok(report) = serde_json::from_value::<Progress>(report) {
                    let _ = ledger.mark(&report);
                }
            }
            _ => {}
        }
    }
    ledger
}

/// For `giants-drink try`: one design for a made-up brief, after the challenges recorded in
/// `events` (the text of a run's `events.jsonl`, real or written by hand; may be empty).
pub async fn try_design(player: &str, state: &str, events: &str) -> Result<String, String> {
    let backend = Backend::from_env().map_err(|error| error.to_string())?;
    let record = Recorder::disabled();
    let ledger = Mutex::new(ledger_from(events));
    println!("{}\n", ledger.lock().unwrap().story());
    design(&backend, &record, &ledger, Design { player: player.into(), state: state.into() }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_the_question_and_the_thread_are_read_from_a_design() {
        let plan = plan_of("DECISION: x\nPLACE: `turns`: Who winds the clock?\nIDEA: y\nNEXT: a key,\nand a door.\n");
        assert_eq!(plan, Plan { place: Place::Turns, question: "Who winds the clock?".into(), next: "a key, and a door.".into() });
        assert_eq!(plan_of("**PLACE:** Opens - why?").place, Place::Opens);
        assert_eq!(plan_of("**PLACE:** Opens - why?").question, "why?");
        assert_eq!(plan_of("no labels").place, Place::Deepens);
    }

    #[test]
    fn a_ledger_is_rebuilt_from_a_recording() {
        let events = [
            json!({ "t": 1.0, "type": "design", "answer": "PLACE: turns, why?\nNEXT: a key" }),
            json!({ "t": 2.0, "type": "challenge", "action": "started", "name": "a", "how": "" }),
            json!({ "t": 3.0, "type": "input", "name": "ignored" }),
            json!({ "t": 4.0, "type": "challenge", "action": "solved", "name": "a", "how": "with awk" }),
        ];
        let story = ledger_from(&events.map(|event| event.to_string()).join("\n")).story();
        assert!(story.contains("a (a turn), solved: with awk\n  It was designed to leave: a key"), "{story}");
        assert!(story.contains("Chapters turned: 1."));
    }
}
