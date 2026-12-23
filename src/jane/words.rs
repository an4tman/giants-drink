//! Chance and memory for the writers: random dictionary words, and short files of what was used before.

use std::{io::Write, time::Duration};

/// A number from `low` to `high`, both included, different each time it is asked for.
pub(super) fn roll(low: usize, high: usize) -> usize {
    static ROLLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as usize)
        .unwrap_or(0);
    let turn = ROLLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mixed = (nanos / 1000) ^ (std::process::id() as usize).wrapping_mul(2_654_435_761) ^ turn.wrapping_mul(40_503);
    low + mixed % (high - low + 1)
}

pub(super) fn blank_image() -> String {
    std::env::var("GIANTS_DRINK_BLANK_IMAGE").unwrap_or_else(|_| {
        format!("{}:blank", std::env::var("GIANTS_DRINK_IMAGE").unwrap_or_else(|_| "giants-drink-world".into()))
    })
}

/// The words of a dictionary listing that are plain enough to hand to a writer.
pub(super) fn plain_words(listing: &str) -> Vec<String> {
    listing
        .lines()
        .map(str::trim)
        .filter(|word| (4..=11).contains(&word.len()) && word.chars().all(|c| c.is_ascii_lowercase()))
        .map(str::to_string)
        .collect()
}

/// Three words drawn at random from the dictionary in the world image (`/usr/share/dict/words`).
///
/// They are what makes one run's scene, and one challenge, unlike another's. A model given
/// the same request twice gives much the same answer twice, whatever it is told about being
/// original; three unrelated words to start from send it somewhere else each time, without
/// anyone choosing where. `None` if the image has no dictionary (an old image: rebuild it).
pub(super) async fn random_words() -> Option<String> {
    static POOL: tokio::sync::OnceCell<Vec<String>> = tokio::sync::OnceCell::const_new();
    let pool = POOL
        .get_or_init(|| async {
            let image = blank_image();
            let run = tokio::process::Command::new("docker")
                .args(["run", "--rm", "--network", "none", "--entrypoint", "shuf", &image, "-n", "600", "/usr/share/dict/words"])
                .kill_on_drop(true)
                .output();
            match tokio::time::timeout(Duration::from_secs(15), run).await {
                Ok(Ok(output)) if output.status.success() => plain_words(&String::from_utf8_lossy(&output.stdout)),
                _ => Vec::new(),
            }
        })
        .await;
    if pool.len() < 30 {
        return None;
    }
    let mut drawn: Vec<&str> = Vec::new();
    while drawn.len() < 3 {
        let word = pool[roll(0, pool.len() - 1)].as_str();
        if !drawn.contains(&word) {
            drawn.push(word);
        }
    }
    Some(drawn.join(", "))
}

/// The last `keep` lines of a memory file beside the runs, newest first, each cut to `words` words.
pub(super) fn remembered(file: &str, keep: usize, words: usize) -> String {
    let text = std::fs::read_to_string(crate::record::runs_dir().join(file)).unwrap_or_default();
    let lines: Vec<String> =
        text.lines().rev().take(keep).map(|line| line.split_whitespace().take(words).collect::<Vec<_>>().join(" ")).collect();
    if lines.is_empty() { "none yet".to_string() } else { format!("\n- {}", lines.join("\n- ")) }
}

pub(super) fn remember(file: &str, line: &str) {
    let path = crate::record::runs_dir().join(file);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{}", line.replace('\n', " ").trim());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_words_are_drawn_from_a_dictionary() {
        assert_eq!(plain_words("A\nAOL\nabbey's\ncat\nlantern\n\u{e9}clair\nmarsupial\nuncharacteristically\n"), ["lantern", "marsupial"]);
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
}
