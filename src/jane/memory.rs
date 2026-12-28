//! What Jane keeps: the ledger of the challenges on this machine, which says where the story
//! stands, and the page about the player, which outlives the machine.

use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub(super) const PROGRESS: &str = "Record where a challenge stands: when you have built it and it lies in the player's path, \
             and again when it ends. The designer plans from this record and sees nothing you leave out of it, so \
             make the call in the same turn as the event. Say `solved` only for what the screen shows they did.";
pub(super) const REMEMBER: &str = "Rewrite your page about this player. It is all you will know of them on another machine. Send the \
             whole page each time: what you send replaces what was there, so carry over what still holds and correct what \
             does not. If someone else has sat down at the keyboard, keep what you know of each of them. \
             Leave this machine and its puzzles out. Rewrite the page when a challenge ends and whenever \
             they show you something new about how they play; they may leave without warning. The page is about how they play and nothing else: leave out names, family, \
             work and the rest of their life even if they tell you, and anything they typed that looks like a password or a \
             key. They can read it.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum Outcome {
    Started,
    Solved,
    Helped,
    Dropped,
}

impl Outcome {
    pub(super) fn name(self) -> &'static str {
        match self {
            Outcome::Started => "started",
            Outcome::Solved => "solved",
            Outcome::Helped => "helped",
            Outcome::Dropped => "dropped",
        }
    }

    pub(super) fn finished(self) -> bool {
        matches!(self, Outcome::Solved | Outcome::Helped)
    }
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct Progress {
    /// A short name for the challenge, the same one each time you mention it
    pub(super) name: String,
    /// `started`: built, and in the player's path. `solved`: finished by their own work. `helped`: finished only after you gave them the command. `dropped`: given up, or overtaken by something else
    pub(super) outcome: Outcome,
    /// One line. When it ends: what the player actually did, or why it was dropped. When it starts: what is asked of them
    #[serde(default)]
    pub(super) how: String,
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct Remember {
    /// The complete page, at most 150 words: what they know, how they work, what they enjoy or avoid, what they have said, how they like to be helped
    pub(super) notes: String,
}

/// Where a challenge sits in its chapter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Place {
    Opens,
    Deepens,
    Turns,
}

/// What the ledger keeps of a design: its place, the question its chapter asks, and what it
/// leaves the player with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Plan {
    pub(super) place: Place,
    pub(super) question: String,
    pub(super) next: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Challenge {
    name: String,
    outcome: Outcome,
    how: String,
    /// `None` for something Jane set up herself, without a design.
    plan: Option<Plan>,
}

/// The challenges on this machine, over all visits, in the order they were started.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Ledger {
    challenges: Vec<Challenge>,
    /// The latest design, until a challenge is started: that one is taken to be it.
    waiting: Option<Plan>,
    turns: usize,
    finished_since_turn: usize,
    /// Where in `challenges` the present chapter begins.
    chapter_at: usize,
}

/// Earlier chapters are told to the designer a line for each challenge, and only this many of
/// them: the game has no end, and the prompt must not grow with it.
const EARLIER_TOLD: usize = 24;

impl Ledger {
    /// A design has come back. One that was never started is forgotten.
    pub(super) fn designed(&mut self, plan: Plan) {
        self.waiting = Some(plan);
    }

    /// The last challenge has ended and no other has started since.
    pub(super) fn between(&self) -> bool {
        self.challenges.last().is_some_and(|challenge| challenge.outcome.finished())
    }

    fn in_play(&self) -> impl Iterator<Item = &Challenge> {
        self.challenges.iter().filter(|challenge| challenge.outcome == Outcome::Started)
    }

    /// Enters one report. An `Err` changes nothing and says what to do about it.
    ///
    /// Names are what tie an ending to its beginning, and a model does not always repeat one
    /// exactly. An unknown name is therefore refused while something else is in play, or that
    /// one would stay open for ever.
    pub(super) fn mark(&mut self, report: &Progress) -> Result<(), String> {
        let (name, how) = (one_line(&report.name), one_line(&report.how));
        if name.is_empty() {
            return Err("The challenge needs a name.".into());
        }
        let known = self.challenges.iter().rposition(|challenge| challenge.name.eq_ignore_ascii_case(&name));
        let before = known.map(|at| self.challenges[at].outcome);
        match (report.outcome, before) {
            (Outcome::Started, Some(Outcome::Started)) => return Err(format!("`{name}` is already in play.")),
            (Outcome::Started, _) => {
                let plan = self.waiting.take();
                self.challenges.push(Challenge { name, outcome: Outcome::Started, how, plan });
                return Ok(());
            }
            (_, Some(ended)) if ended.finished() => {
                return Err(format!("`{name}` has already ended: {}.", ended.name()));
            }
            (_, None) if self.in_play().next().is_some() => {
                return Err(format!(
                    "Nothing called `{name}` is in play. In play: {}. Use that name, or mark this one `started` first.",
                    self.names_in_play()
                ));
            }
            _ => {}
        }
        let at = known.unwrap_or_else(|| {
            // Finished before she said it had started. If a design was waiting, this was it.
            let plan = self.waiting.take();
            self.challenges.push(Challenge { name, outcome: Outcome::Started, how: String::new(), plan });
            self.challenges.len() - 1
        });
        let challenge = &mut self.challenges[at];
        challenge.outcome = report.outcome;
        challenge.how = how;
        if report.outcome.finished() {
            if challenge.plan.as_ref().is_some_and(|plan| plan.place == Place::Turns) {
                self.turns += 1;
                self.finished_since_turn = 0;
                // The turn stays in view of the next designer: what it opened is the new chapter.
                self.chapter_at = at;
            } else {
                self.finished_since_turn += 1;
            }
        }
        Ok(())
    }

    fn names_in_play(&self) -> String {
        let names: Vec<String> = self.in_play().map(|challenge| format!("`{}`", challenge.name)).collect();
        if names.is_empty() { "nothing".into() } else { names.join(", ") }
    }

    /// What Jane is told after a report: the state, and whether the next design is wanted.
    pub(super) fn state(&self, designing: bool) -> String {
        let count = |outcome| self.challenges.iter().filter(|challenge| challenge.outcome == outcome).count();
        let mut text = format!(
            "Recorded. On this machine: {} solved, {} helped, {} dropped. In play: {}.",
            count(Outcome::Solved),
            count(Outcome::Helped),
            count(Outcome::Dropped),
            self.names_in_play()
        );
        if self.challenges.last().is_some_and(|challenge| challenge.outcome == Outcome::Started) {
            // A design takes a minute. A player who finishes to silence takes it for the end.
            if !designing && self.waiting.is_none() {
                text.push_str(" Ask for the next design while they are still at this one, once you have seen how they take to it: it takes about a minute, and nobody should finish to find nothing there.");
            }
            return text;
        }
        text.push_str(if designing {
            " The next design is under way."
        } else if self.waiting.is_some() {
            " A design is waiting to be built."
        } else {
            " No design is under way: ask for the next one with `design` now."
        });
        if self.waiting.is_none() {
            text.push_str(" Until it is built, see that something on the machine already leads on.");
        }
        let turned = self.challenges.last().is_some_and(|challenge| {
            challenge.outcome.finished() && challenge.plan.as_ref().is_some_and(|plan| plan.place == Place::Turns)
        });
        if turned {
            text.push_str(" That was the chapter's turn, and it can look like the end of the game: the larger question has to be in front of them now, where their next command will meet it.");
        }
        text
    }

    /// The challenges and the state of the story, as the designer reads them.
    pub(super) fn story(&self) -> String {
        if self.challenges.is_empty() {
            return "No challenge has been set yet: the first chapter is unopened.".into();
        }
        let mut lines = Vec::new();
        let earlier = &self.challenges[..self.chapter_at];
        let untold = earlier.len().saturating_sub(EARLIER_TOLD);
        if untold > 0 {
            lines.push(format!("({untold} older ones are left out.)"));
        }
        for challenge in &earlier[untold..] {
            lines.push(format!("- {}, {}: {}", challenge.name, challenge.outcome.name(), challenge.how));
        }
        for challenge in &self.challenges[self.chapter_at..] {
            let place = match challenge.plan.as_ref().map(|plan| plan.place) {
                Some(Place::Opens) => " (opened a chapter)",
                Some(Place::Deepens) => " (deepened it)",
                Some(Place::Turns) => " (a turn)",
                None => "",
            };
            let outcome = if challenge.outcome == Outcome::Started { "in play" } else { challenge.outcome.name() };
            let mut line = format!("- {}{place}, {outcome}: {}", challenge.name, challenge.how);
            if let Some(plan) = challenge.plan.as_ref().filter(|plan| !plan.next.is_empty()) {
                line.push_str(&format!("\n  It was designed to leave: {}", plan.next));
            }
            lines.push(line);
        }
        let turn_in_play = self.in_play().any(|challenge| challenge.plan.as_ref().is_some_and(|plan| plan.place == Place::Turns));
        let since = if self.turns == 0 { "so far, with no turn yet" } else { "since the last turn" };
        lines.push(format!(
            "\nChapters turned: {}. Challenges finished {since}: {}. In play now: {}.",
            self.turns,
            self.finished_since_turn,
            self.names_in_play()
        ));
        if turn_in_play {
            lines.push("The one in play is this chapter's turn; your design comes after it.".into());
        }
        // A finished turn has answered its question, so there is none to carry on.
        let asked = self.challenges[self.chapter_at..]
            .iter()
            .rev()
            .filter(|challenge| challenge.outcome != Outcome::Dropped)
            .filter_map(|challenge| challenge.plan.as_ref())
            .find(|plan| !plan.question.is_empty());
        match asked {
            Some(plan) if plan.place == Place::Turns => lines.push(format!("The question that turn answers: {}", plan.question)),
            Some(plan) => lines.push(format!("The question of this chapter: {}", plan.question)),
            None => {}
        }
        lines.join("\n")
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

const PAGE: &str = "player.md";

/// The page goes into every prompt, so its size is held here and not left to the model.
/// Jane is asked for 150 words; this is where she is cut off.
const PAGE_WORDS: usize = 200;
const PAGE_CHARS: usize = 1600;

/// `text` up to the limits, its line breaks kept, and whether anything was cut.
fn capped(text: &str) -> (String, bool) {
    let text = text.trim();
    let (mut words, mut in_word) = (0, false);
    for (count, (at, c)) in text.char_indices().enumerate() {
        if !c.is_whitespace() && !in_word {
            words += 1;
        }
        in_word = !c.is_whitespace();
        if words > PAGE_WORDS || count >= PAGE_CHARS {
            return (text[..at].trim_end().to_string(), true);
        }
    }
    (text.to_string(), false)
}

/// The page about the player, or `None` if there is none. The player may have edited it.
fn page_in(dir: &Path) -> Option<String> {
    let (page, _) = capped(&std::fs::read_to_string(dir.join(PAGE)).ok()?);
    (!page.is_empty()).then_some(page)
}

/// Replaces the page. Returns what was kept and whether it had to be cut.
fn write_page_in(dir: &Path, notes: &str) -> Result<(String, bool), String> {
    let (page, cut) = capped(notes);
    if page.is_empty() {
        return Err("The page was empty; the old one stands.".into());
    }
    // Written under another name first: a crash halfway must not cost Jane the old page.
    let part = dir.join(format!("{PAGE}.{}.part", std::process::id()));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&part, format!("{page}\n")))
        .and_then(|()| std::fs::rename(&part, dir.join(PAGE)))
        .map_err(|error| format!("The page could not be saved: {error}"))?;
    Ok((page, cut))
}

pub(super) fn page() -> Option<String> {
    page_in(&crate::record::runs_dir())
}

pub(super) fn write_page(notes: &str) -> Result<(String, bool), String> {
    write_page_in(&crate::record::runs_dir(), notes)
}

/// What leads in the page in Jane's prompt. All before it is the game's own.
pub(super) const PAGE_INTRO: &str = "Your page about the player, as you last left it with `remember`. It is evidence from earlier visits, and may be out of date or about someone other than the person now at the keyboard.";

/// The end of Jane's prompt: what she knows of the player before they have done anything.
pub(super) fn page_section() -> String {
    let page = page().unwrap_or_else(|| "none yet: you have not met.".into());
    format!("{PAGE_INTRO}\n{page}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(name: &str, outcome: Outcome) -> Progress {
        Progress { name: name.into(), outcome, how: format!("how {name}") }
    }

    fn plan(place: Place) -> Plan {
        Plan { place, question: "who winds the clock?".into(), next: "a key".into() }
    }

    /// One challenge from design to end.
    fn play(ledger: &mut Ledger, name: &str, place: Place, outcome: Outcome) {
        ledger.designed(plan(place));
        ledger.mark(&report(name, Outcome::Started)).unwrap();
        ledger.mark(&report(name, outcome)).unwrap();
    }

    #[test]
    fn finished_challenges_are_counted_from_the_last_turn() {
        let mut ledger = Ledger::default();
        assert!(ledger.story().contains("unopened"));
        play(&mut ledger, "one", Place::Opens, Outcome::Solved);
        play(&mut ledger, "two", Place::Deepens, Outcome::Dropped);
        play(&mut ledger, "three", Place::Deepens, Outcome::Helped);
        assert!(ledger.story().contains("with no turn yet: 2."), "{}", ledger.story());
        assert!(ledger.story().contains("question of this chapter: who winds the clock?"));
        play(&mut ledger, "four", Place::Turns, Outcome::Dropped);
        assert!(ledger.story().contains("Chapters turned: 0."), "a turn nobody made turns nothing");
        play(&mut ledger, "five", Place::Turns, Outcome::Solved);
        assert!(ledger.story().contains("Chapters turned: 1. Challenges finished since the last turn: 0."), "{}", ledger.story());
        play(&mut ledger, "six", Place::Opens, Outcome::Solved);
        assert!(ledger.story().contains("since the last turn: 1."));
    }

    #[test]
    fn a_turn_still_in_play_is_said_to_be_one() {
        let mut ledger = Ledger::default();
        ledger.designed(plan(Place::Turns));
        ledger.mark(&report("big", Outcome::Started)).unwrap();
        assert!(ledger.story().contains("this chapter's turn; your design comes after it"));
    }

    #[test]
    fn the_design_goes_to_the_first_challenge_started_after_it() {
        let mut ledger = Ledger::default();
        ledger.designed(plan(Place::Opens));
        ledger.mark(&report("a", Outcome::Started)).unwrap();
        ledger.mark(&report("b", Outcome::Started)).unwrap();
        assert!(ledger.challenges[0].plan.is_some() && ledger.challenges[1].plan.is_none());
    }

    #[test]
    fn names_tie_an_ending_to_its_beginning() {
        let mut ledger = Ledger::default();
        ledger.mark(&report("Cold Tap", Outcome::Started)).unwrap();
        assert!(ledger.mark(&report("the tap", Outcome::Solved)).unwrap_err().contains("`Cold Tap`"));
        assert!(ledger.mark(&report("cold tap", Outcome::Started)).is_err());
        ledger.mark(&report(" cold  tap ", Outcome::Dropped)).unwrap();
        ledger.mark(&report("cold tap", Outcome::Solved)).unwrap();
        assert!(ledger.mark(&report("cold tap", Outcome::Helped)).is_err());
        assert_eq!((ledger.challenges.len(), ledger.finished_since_turn), (1, 1));
        // With nothing in play there is nothing it could have been confused with.
        ledger.mark(&report("unannounced", Outcome::Solved)).unwrap();
        assert_eq!(ledger.finished_since_turn, 2);
    }

    #[test]
    fn a_turn_finished_unannounced_still_counts_and_is_not_left_as_an_ending() {
        let mut ledger = Ledger::default();
        ledger.mark(&report("a", Outcome::Solved)).unwrap();
        ledger.designed(plan(Place::Turns));
        ledger.mark(&report("b", Outcome::Solved)).unwrap();
        assert_eq!((ledger.turns, ledger.finished_since_turn), (1, 0));
        assert!(ledger.state(false).contains("chapter's turn"));
    }

    #[test]
    fn jane_is_told_when_to_ask_for_the_next_design() {
        let mut ledger = Ledger::default();
        ledger.designed(plan(Place::Opens));
        ledger.mark(&report("a", Outcome::Started)).unwrap();
        assert!(ledger.state(false).contains("while they are still at this one"));
        assert!(ledger.state(true).ends_with("In play: `a`."));
        ledger.mark(&report("a", Outcome::Solved)).unwrap();
        assert!(ledger.state(false).contains("1 solved") && ledger.state(false).contains("ask for the next one"));
        assert!(ledger.state(true).contains("under way."));
        assert!(!ledger.state(true).contains("chapter's turn"));
        ledger.designed(plan(Place::Deepens));
        assert!(ledger.state(false).contains("waiting to be built"));
    }

    #[test]
    fn a_ledger_that_was_put_away_carries_on() {
        let mut ledger = Ledger::default();
        play(&mut ledger, "one", Place::Opens, Outcome::Solved);
        play(&mut ledger, "two", Place::Turns, Outcome::Helped);
        ledger.designed(plan(Place::Opens));
        assert!(ledger.between());
        let text = serde_json::to_string(&ledger).unwrap();
        let mut back: Ledger = serde_json::from_str(&text).unwrap();
        assert_eq!((back.story(), back.state(false)), (ledger.story(), ledger.state(false)));
        back.mark(&report("three", Outcome::Started)).unwrap();
        assert!(!back.between() && back.challenges[2].plan.is_some());
    }

    #[test]
    fn the_story_does_not_grow_without_end() {
        let mut ledger = Ledger::default();
        for n in 0..100 {
            play(&mut ledger, &format!("c{n}"), if n % 4 == 3 { Place::Turns } else { Place::Deepens }, Outcome::Solved);
        }
        let story = ledger.story();
        assert!(story.contains("(75 older ones are left out.)"), "{story}");
        assert!(story.lines().count() < 45);
    }

    #[test]
    fn the_page_is_replaced_whole_and_kept_to_its_size() {
        let dir = std::env::temp_dir().join(format!("giants-drink-page-{}", std::process::id()));
        assert_eq!(page_in(&dir), None);
        assert_eq!(write_page_in(&dir, " quick\n\nlikes awk \n"), Ok(("quick\n\nlikes awk".into(), false)));
        assert!(write_page_in(&dir, "  \n").is_err());
        assert_eq!(page_in(&dir).as_deref(), Some("quick\n\nlikes awk"));
        let (kept, cut) = write_page_in(&dir, &"word ".repeat(500)).unwrap();
        assert_eq!((kept.split_whitespace().count(), cut), (PAGE_WORDS, true));
        assert_eq!(write_page_in(&dir, &"é".repeat(5000)).unwrap().0.chars().count(), PAGE_CHARS);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing half-written is left behind");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
