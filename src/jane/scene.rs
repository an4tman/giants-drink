//! The opening scene: written for one run, built into a blank machine, or written ahead for a later run; and the loading screen's lines.

use std::time::{Duration, Instant};

use anthropic::types::beta::messages::BetaEffortLevel;
use serde::Deserialize;
use serde_json::json;

use super::{design::SCENE_NOTES, model::*, words::*};
use crate::record::Recorder;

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
    /// What the build script printed.
    pub log: String,
}

pub(super) const SCENE_WRITER: &str = include_str!("../prompts/scene.txt");

pub(super) fn section<'a>(text: &'a str, label: &str, next: Option<&str>) -> Option<&'a str> {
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
    Some(Scene { hostname, login, premise, build, notes, log: String::new() })
}

pub(super) fn scenes_dir() -> std::path::PathBuf {
    crate::record::runs_dir().join("scenes")
}

pub(super) fn waiting_scenes() -> Vec<std::path::PathBuf> {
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

pub(super) fn scene_writer(pace: Pace) -> String {
    let (size, details, notes) = match pace {
        Pace::Waiting => (
            "It is small: the player is waiting at a blank screen while you write, so a build script of at most 40 lines, with no generated filler and no long texts.",
            "Four or five",
            "200",
        ),
        Pace::Ahead => (
            "It is as rich as it needs to be: nobody is waiting while you write, so take the room to make each detail exact and the machine feel lived in. The build script must still finish in under 30 seconds.",
            "Five to eight",
            "400",
        ),
    };
    SCENE_WRITER.replace("{SIZE}", size).replace("{DETAILS}", details).replace("{NOTES}", notes)
}

/// Writes a scene. `None` (no credentials, a failed or malformed answer, or
/// `GIANTS_DRINK_SCENE=stock`) means there is none.
pub async fn write_scene(record: &Recorder, pace: Pace) -> Option<Scene> {
    if std::env::var("GIANTS_DRINK_SCENE").as_deref() == Ok("stock") {
        return None;
    }
    let backend = Backend::from_env().ok()?;
    let words = random_words().await;
    if words.is_none() {
        record.event("error", json!({ "message": "no dictionary in the world image: scenes will be more alike. Rebuild the image." }));
    }
    let words = words.map(|words| format!("Words: {words}.\n\n")).unwrap_or_default();
    // What earlier runs were about, a line each: enough to steer clear of, too little to copy.
    let ask = format!("{words}Write the scene.\n\nPremises used on earlier runs: {}", remembered("premises.log", 6, 25));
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
    let scene = parse_scene(&answer);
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
        remember("premises.log", &scene.premise);
    }
    scene
}

/// How many scenes are kept waiting for later runs.
pub(super) const SCENES_AHEAD: usize = 2;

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
            "run", "-d", "--rm", "--name", &scratch, "--hostname", &scene.hostname,
            "-u", "root", "--entrypoint", "sleep",
        ])
        .args(crate::shell::LIMITS)
        .args([&blank_image, "180"])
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

pub(super) async fn exec_with_input(container: &str, command: &[&str], input: &str, limit: Duration) -> String {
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

/// The designer is told of the scene, also of one that was built on an earlier visit.
pub fn recall_scene(scene: &Scene) {
    let _ = SCENE_NOTES.set(format!("Its premise: {}\n{}", scene.premise, scene.notes));
}

/// Plants the scene in a waiting machine. Its shell is let start by `machine::release`.
pub async fn build_scene(container: &str, scene: &mut Scene, record: &Recorder) {
    let minute = Duration::from_secs(60);
    let login = format!("{}\n", scene.login);
    exec_with_input(container, &["sh", "-c", "mkdir -p /etc/outpost && cat > /etc/outpost/login"], &login, minute).await;
    // Background processes a script leaves behind keep the pipes open; the limit covers that.
    scene.log = exec_with_input(container, &["bash", "-l", "-s"], &scene.build, minute).await;
    exec_with_input(container, &["sh", "-c", "chown -R player:player /home/player 2>/dev/null"], "", minute).await;
    record.event("scene_built", json!({ "hostname": scene.hostname, "login": scene.login, "premise": scene.premise, "log": scene.log }));
    recall_scene(scene);
}

pub(super) const LOADING_WRITER: &str = include_str!("../prompts/loading.txt");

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

#[cfg(test)]
mod tests {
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
    fn loading_lines_are_tidied_and_the_unfit_dropped() {
        let lines = loading_lines_from("1. Aging the log files.\n- sweeping up, badly\nok\nsweeping up, badly\n\nthis one goes on for far too long to fit on the line of a loading screen at all");
        assert_eq!(lines, ["aging the log files", "sweeping up, badly"]);
    }

    #[test]
    fn a_scene_with_a_part_missing_is_refused() {
        assert_eq!(parse_scene("HOSTNAME\nx\nLOGIN\nhi\nPREMISE\nwhy\nNOTES\nn"), None);
        assert_eq!(parse_scene("no labels at all"), None);
    }
}
