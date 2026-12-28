//! The player's machine as it is kept between plays: one stopped container, and one file beside
//! the runs that says which it is and what Jane remembers of it.
//!
//! Leaving is a power-off and coming back is a boot. Files survive and processes do not, so the
//! game notes what is running, and on the way back tells Jane what is gone.

use std::{
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::{
    jane::{Mind, Scene},
    record::unix_now,
};

const FILE: &str = "machine.json";
const LOCK: &str = "machine.lock";

/// Run as root at every start after the first, if it is there. An old name for an old custom:
/// a player who finds it can look it up.
pub const BOOT_SCRIPT: &str = "/etc/rc.local";
pub const BOOT_LOG: &str = "/var/log/boot.log";

/// Lets the player's shell start (see `world/base/usr/local/lib/outpost/rc`) and then takes the
/// signal away again: it would survive a power cut, and the next start would not wait.
pub const RELEASE: &str = r#"touch /run/outpost-ready; n=0
while [ "$(cat /proc/1/comm)" = rc ] && [ $n -lt 100 ]; do sleep 0.05; n=$((n + 1)); done
rm -f /run/outpost-ready"#;

/// Something that was running when the machine was last looked at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Process {
    pub user: String,
    pub dir: String,
    /// The command line, quoted for a shell.
    pub command: String,
    /// It belonged to the player's terminal, and was not a service.
    pub terminal: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Machine {
    pub container: String,
    /// The scene has been built. A machine that was left before that is of no use to anyone.
    pub built: bool,
    /// When the game was last known to be running on it.
    pub left: u64,
    /// A game is running on it, or was when it ended without a goodbye.
    pub open: bool,
    /// What was running, oldest first; `None` if that could not be found out.
    pub running: Option<Vec<Process>>,
    /// It has been started and Jane has not yet dealt with what was lost, so `running` stands.
    pub waking: bool,
    /// How often Jane has spoken: her looks grow with it.
    pub said: u32,
    pub scene: Scene,
    pub mind: Mind,
}

impl Machine {
    pub fn new(scene: Scene) -> Self {
        // Not named for the process alone: the name has to stay free for years.
        let container = format!("giants-drink-kept-{}-{}", unix_now(), std::process::id());
        Self { container, scene, open: true, ..Default::default() }
    }
}

/// The right to use the kept machine, held by one game at a time, and its file.
#[derive(Clone)]
pub struct Keeper(Arc<Held>);

struct Held {
    dir: PathBuf,
    machine: Mutex<Option<Machine>>,
    /// Locked for as long as this is open, so a game that is killed lets go of it.
    _lock: File,
}

/// What `Keeper::open` found.
pub enum Opened {
    Mine(Keeper),
    /// Another game has the machine.
    Taken,
}

impl Keeper {
    /// Takes the machine of the runs folder `dir`. The text is something the player should
    /// know: a file that could not be read is put aside, not thrown away.
    pub fn open(dir: &Path) -> std::io::Result<(Opened, Option<String>)> {
        std::fs::create_dir_all(dir)?;
        let lock = File::options().create(true).append(true).open(dir.join(LOCK))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok((Opened::Taken, None)),
            Err(TryLockError::Error(error)) => return Err(error),
        }
        let (machine, problem) = match std::fs::read_to_string(dir.join(FILE)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (None, None),
            Err(error) => return Err(error),
            Ok(text) => match serde_json::from_str(&text) {
                Ok(machine) => (Some(machine), None),
                Err(_) => {
                    std::fs::rename(dir.join(FILE), aside(dir))?;
                    (
                        None,
                        Some(format!("The file about your machine could not be read and is now called {FILE}.old. This is a new machine.")),
                    )
                }
            },
        };
        let held = Held { dir: dir.into(), machine: Mutex::new(machine), _lock: lock };
        Ok((Opened::Mine(Keeper(Arc::new(held))), problem))
    }

    pub fn machine(&self) -> Option<Machine> {
        self.0.machine.lock().expect("no panic while held").clone()
    }

    /// Changes what is known of the machine, for the next save.
    pub fn note(&self, change: impl FnOnce(&mut Machine)) {
        if let Some(machine) = self.0.machine.lock().expect("no panic while held").as_mut() {
            change(machine);
        }
    }

    /// The same, and saves. Never stops the game: the player's shell matters more.
    pub fn save(&self, change: impl FnOnce(&mut Machine)) -> std::io::Result<()> {
        let mut held = self.0.machine.lock().expect("no panic while held");
        let Some(machine) = held.as_mut() else { return Ok(()) };
        change(machine);
        machine.left = unix_now();
        write_whole(&self.0.dir.join(FILE), &serde_json::to_vec(machine)?)
    }

    /// Puts a new machine in the place of the old one. The old container goes before the file
    /// forgets it, and the file knows the new one before it is made, so that wherever this is
    /// cut short no container is left that nothing knows of.
    pub fn replace(&self, machine: Machine) -> std::io::Result<()> {
        if let Some(old) = self.machine() {
            remove(&old.container);
        }
        *self.0.machine.lock().expect("no panic while held") = Some(machine);
        self.save(|_| {})
    }

    /// Lets go of a machine that will not start, without destroying it.
    pub fn put_aside(&self) {
        self.0.machine.lock().expect("no panic while held").take();
        let _ = std::fs::rename(self.0.dir.join(FILE), aside(&self.0.dir));
    }
}

fn aside(dir: &Path) -> PathBuf {
    dir.join(format!("{FILE}.old"))
}

/// Written under another name, brought to the disk, and only then given its own: whatever
/// happens, the file is the old one or the new one.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("json.part");
    // It holds what was on the player's screen, so nobody else on the computer may read it.
    let mut options = File::options();
    std::os::unix::fs::OpenOptionsExt::mode(options.write(true).create(true).truncate(true), 0o600);
    let mut file = options.open(&part)?;
    std::io::Write::write_all(&mut file, bytes)?;
    file.sync_all()?;
    std::fs::rename(&part, path)
}

// ---- Docker ----

async fn docker(args: &[&str], limit: Duration) -> Result<Output, String> {
    let run = Command::new("docker").args(args).stdin(Stdio::null()).kill_on_drop(true).output();
    match tokio::time::timeout(limit, run).await {
        Err(_) => Err("docker did not answer".into()),
        Ok(Err(error)) => Err(format!("docker could not be run: {error}")),
        Ok(Ok(output)) => Ok(output),
    }
}

/// Why a machine did not come up.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// There is no such container any more.
    Gone,
    WillNotStart(String),
    /// Docker itself has a problem, which says nothing about the machine.
    NoDocker(String),
}

fn trouble(said: &str, otherwise: fn(String) -> Trouble) -> Trouble {
    // Not merely "no such", which a missing file inside the machine would also say.
    let lower = said.to_lowercase();
    if lower.contains("no such container") || lower.contains("no such object") {
        return Trouble::Gone;
    }
    otherwise(said.lines().next().unwrap_or("no reason given").trim().to_string())
}

/// Starts the machine; its shell waits for `RELEASE`. One left running by a game that was killed
/// is switched off first. What was running on it is then still to be seen, and is returned.
pub async fn start(machine: &Machine) -> Result<Option<Vec<Process>>, Trouble> {
    let name = machine.container.as_str();
    let found = docker(&["inspect", "-f", "{{.State.Running}}", name], Duration::from_secs(10)).await.map_err(Trouble::NoDocker)?;
    if !found.status.success() {
        return Err(trouble(&String::from_utf8_lossy(&found.stderr), Trouble::NoDocker));
    }
    let mut seen = None;
    if String::from_utf8_lossy(&found.stdout).trim() == "true" {
        seen = running(name).await;
        stop(name, true);
    }
    let started = docker(&["start", name], Duration::from_secs(30)).await.map_err(Trouble::NoDocker)?;
    if !started.status.success() {
        return Err(trouble(&String::from_utf8_lossy(&started.stderr), Trouble::WillNotStart));
    }
    Ok(seen)
}

/// Switches the machine off. bash ignores TERM, and a KILL would cost the player the history of
/// their shell, but on HUP it saves that and goes at once. `shell` says whether it has started:
/// what waits in its place knows no HUP.
pub fn stop(container: &str, shell: bool) {
    quietly(&["stop", "-s", if shell { "HUP" } else { "KILL" }, "-t", "1", container]);
}

pub fn remove(container: &str) {
    quietly(&["rm", "-f", container]);
}

fn quietly(args: &[&str]) {
    let _ = std::process::Command::new("docker").args(args).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// Runs the boot script if there is one. Returns how it went, for Jane.
pub async fn boot(container: &str) -> Option<String> {
    let script = format!("[ -x {BOOT_SCRIPT} ] || exit 99; cd /; {BOOT_SCRIPT} </dev/null >{BOOT_LOG} 2>&1; echo $?");
    match docker(&["exec", "-u", "root", container, "sh", "-c", &script], Duration::from_secs(15)).await {
        Ok(output) if output.status.success() => Some(format!("ended with status {}", String::from_utf8_lossy(&output.stdout).trim())),
        Ok(_) => None,
        Err(_) => Some("had not ended after 15 seconds".into()),
    }
}

pub async fn release(container: &str) {
    let _ = docker(&["exec", "-u", "root", container, "sh", "-c", RELEASE], Duration::from_secs(15)).await;
}

/// What is running, oldest first, without the player's shell. `None` if it cannot be found out.
pub async fn running(container: &str) -> Option<Vec<Process>> {
    let look = ["exec", "-u", "root", container, "perl", "-e", include_str!("running.pl")];
    let output = docker(&look, Duration::from_secs(2)).await.ok()?;
    output.status.success().then(|| processes(&String::from_utf8_lossy(&output.stdout)))
}

/// Long command lines are kept long: a loop given to `bash -c` exists nowhere else.
const COMMAND_CHARS: usize = 2000;
const MOST: usize = 40;

/// Reads the output of `running.pl`. Only what somebody started is listed: the rest of a
/// process group (the `sleep` in a loop, the workers of a server) comes back with its parent.
fn processes(listing: &str) -> Vec<Process> {
    struct Row<'a> {
        pid: u64,
        parent: u64,
        group: u64,
        started: u64,
        terminal: bool,
        rest: [&'a str; 3],
    }
    let mut rows: Vec<Row> = listing
        .split('\x1e')
        .filter_map(|record| {
            let fields: Vec<&str> = record.splitn(9, '\x1f').collect();
            let number = |at: usize| fields.get(at)?.parse::<u64>().ok();
            Some(Row {
                pid: number(0)?,
                parent: number(1)?,
                group: number(2)?,
                terminal: *fields.get(4)? != "0",
                started: number(5)?,
                rest: [fields.get(6)?, fields.get(7)?, fields.get(8)?],
            })
        })
        .collect();
    rows.sort_by_key(|row| (row.started, row.pid));
    let group_of = |pid: u64| rows.iter().find(|row| row.pid == pid).map(|row| row.group);
    rows.iter()
        .filter(|row| row.pid != 1 && group_of(row.parent) != Some(row.group))
        .take(MOST)
        .map(|row| {
            let [user, dir, command] = row.rest;
            let words: Vec<String> = command.trim_end_matches('\0').split('\0').map(quoted).collect();
            let command = words.join(" ").chars().take(COMMAND_CHARS).collect();
            Process { user: user.into(), dir: dir.into(), command, terminal: row.terminal }
        })
        .collect()
}

fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:=,@%+".contains(c);
    if !word.is_empty() && word.chars().all(plain) { word.into() } else { format!("'{}'", word.replace('\'', r"'\''")) }
}

/// What was running before and is not running now.
pub fn lost<'a>(before: &'a [Process], now: &[Process]) -> Vec<&'a Process> {
    let mut now: Vec<&Process> = now.iter().collect();
    before
        .iter()
        .filter(|was| match now.iter().position(|is| is.user == was.user && is.command == was.command) {
            Some(at) => {
                now.swap_remove(at);
                false
            }
            None => true,
        })
        .collect()
}

/// What Jane is told after a start. `now` is what the boot script brought back; `waiting` says
/// that the player is held up until she is done.
pub fn account(machine: &Machine, booted: Option<&str>, now: &[Process], waiting: bool) -> String {
    let mut text = format!(
        "[The player left {}, and the machine was switched off. They are back and it has been started again",
        ago(unix_now().saturating_sub(machine.left))
    );
    text.push_str(if waiting { "; they cannot see it until you end this turn." } else { "." });
    text.push_str(" Its files are as they were; no process survived.");
    if let Some(how) = booted {
        text.push_str(&format!(" `{BOOT_SCRIPT}` was run and {how}; its output is in `{BOOT_LOG}`."));
    }
    if machine.open {
        text.push_str(" The game had been cut off, so the last of what you did may be missing here.");
    }
    if let Some(before) = &machine.running {
        // What sat in the player's terminal is theirs to start again, and nobody waits for it.
        let (theirs, lost): (Vec<_>, Vec<_>) = lost(before, now).into_iter().partition(|process| process.terminal);
        let list = |processes: Vec<&Process>| -> String {
            processes.iter().map(|process| format!("\n- {} in {}: {}", process.user, process.dir, process.command)).collect()
        };
        if before.is_empty() {
            text.push_str(" Nothing was running when it went off.");
        } else if lost.is_empty() {
            text.push_str(" No service that was running when it went off is missing now.");
        } else {
            text.push_str(" Running when it went off and not now, oldest first; restart what should be:");
            text.push_str(&list(lost));
        }
        if !theirs.is_empty() {
            text.push_str(&format!("\nIn the player's terminal when they left:{}", list(theirs)));
        }
    }
    text.push(']');
    text
}

fn ago(seconds: u64) -> String {
    let (n, unit) = match seconds {
        0..120 => return "a moment ago".into(),
        120..7200 => (seconds / 60, "minutes"),
        7200..172_800 => (seconds / 3600, "hours"),
        _ => (seconds / 86_400, "days"),
    };
    format!("{n} {unit} ago")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("giants-drink-machine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn keeper(dir: &Path) -> Keeper {
        match Keeper::open(dir).unwrap() {
            (Opened::Mine(keeper), None) => keeper,
            _ => panic!("not mine"),
        }
    }

    fn process(command: &str, terminal: bool) -> Process {
        Process { user: "root".into(), dir: "/srv".into(), command: command.into(), terminal }
    }

    #[test]
    fn what_is_saved_is_there_for_the_next_game() {
        let dir = folder("saved");
        let first = keeper(&dir);
        assert!(first.machine().is_none());
        first.replace(Machine::new(Scene { premise: "the sea".into(), ..Default::default() })).unwrap();
        first.note(|machine| machine.said = 3);
        first.save(|machine| machine.running = Some(vec![process("sleep 5", false)])).unwrap();
        first.note(|machine| machine.said = 99);
        drop(first);
        let again = keeper(&dir).machine().unwrap();
        assert_eq!((again.said, again.scene.premise.as_str(), again.built, again.open), (3, "the sea", false, true));
        assert_eq!(again.running.unwrap()[0].command, "sleep 5");
        assert!(again.left > 0 && again.container.starts_with("giants-drink-kept-"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_half_written_file_is_never_the_one_that_is_read() {
        let dir = folder("half");
        let first = keeper(&dir);
        first.replace(Machine::new(Scene::default())).unwrap();
        // A crash in the middle of the next save.
        std::fs::write(dir.join("machine.json.part"), "{\"container\":").unwrap();
        drop(first);
        assert!(keeper(&dir).machine().is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unreadable_file_is_put_aside_and_told() {
        let dir = folder("bad");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "not json").unwrap();
        let (_, problem) = Keeper::open(&dir).unwrap();
        assert!(problem.unwrap().contains("could not be read"));
        assert_eq!(std::fs::read_to_string(aside(&dir)).unwrap(), "not json");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_game_at_a_time_has_the_machine() {
        let dir = folder("lock");
        let first = keeper(&dir);
        let second = first.clone();
        assert!(matches!(Keeper::open(&dir).unwrap().0, Opened::Taken));
        drop(first);
        assert!(matches!(Keeper::open(&dir).unwrap().0, Opened::Taken), "a part of the first game still has it");
        drop(second);
        keeper(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_what_somebody_started_is_listed() {
        let row = |fields: [&str; 9]| fields.join("\x1f");
        let listing = [
            row(["1", "0", "1", "1", "34816", "10", "player", "/home/player", "bash\0-l\0"]),
            // A loop that was started second, and its sleep.
            row(["40", "1", "40", "40", "0", "30", "root", "/srv", "bash\0-c\0while :; do echo 'x'; sleep 5; done\0"]),
            row(["41", "40", "40", "40", "0", "90", "root", "/srv", "sleep\x005\0"]),
            row(["30", "1", "30", "30", "0", "20", "nobody", "/", "python3\0/x.py\0"]),
            // The player's own: a nested shell, and a job of that shell.
            row(["50", "1", "50", "1", "34816", "50", "player", "/tmp", "bash\0"]),
            row(["51", "50", "51", "1", "34816", "60", "player", "/tmp", "vim\0\0"]),
            // What the machine's own start-up is doing.
            row(["60", "1", "1", "1", "34816", "70", "player", "/", "sleep\x000.1\0"]),
        ]
        .join("\x1e")
            + "\x1e";
        let list = processes(&listing);
        let commands: Vec<&str> = list.iter().map(|process| process.command.as_str()).collect();
        assert_eq!(commands, ["python3 /x.py", r"bash -c 'while :; do echo '\''x'\''; sleep 5; done'", "bash", "vim"]);
        assert_eq!(list.iter().map(|process| process.terminal).collect::<Vec<_>>(), [false, false, true, true]);
        assert_eq!((list[0].user.as_str(), list[1].dir.as_str()), ("nobody", "/srv"));
        assert!(processes("").is_empty() && processes("junk\x1e1\x1f2\x1e").is_empty());
    }

    #[test]
    fn what_the_boot_script_brought_back_is_not_lost() {
        let before = [process("a", false), process("b", false), process("b", false)];
        assert_eq!(lost(&before, &[process("b", false), process("c", false)]), [&before[0], &before[2]]);
        let mut machine = Machine { running: Some(before.to_vec()), left: unix_now() - 3 * 3600, ..Default::default() };
        let told = account(&machine, Some("ended with status 0"), &before[1..], true);
        assert!(told.contains("3 hours ago") && told.contains("- root in /srv: a]") && told.contains("rc.local` was run"), "{told}");
        assert!(told.contains("until you end this turn") && !told.contains("cut off"));
        machine.open = true;
        let told = account(&machine, None, &before, false);
        assert!(told.contains("is missing now") && told.contains("cut off") && !told.contains("rc.local"), "{told}");
        machine.running = Some(vec![process("vim x", true)]);
        let told = account(&machine, None, &[], false);
        assert!(told.contains("is missing now") && told.contains("terminal when they left:\n- root in /srv: vim x]"), "{told}");
        machine.running = None;
        assert!(!account(&machine, None, &[], false).contains("Running when"));
    }

    #[test]
    fn a_missing_container_is_told_from_a_docker_that_does_not_answer() {
        assert_eq!(trouble("error: no such object: x", Trouble::NoDocker), Trouble::Gone);
        assert_eq!(trouble("Error response from daemon: No such container: x\nfailed", Trouble::WillNotStart), Trouble::Gone);
        assert!(matches!(
            trouble("OCI runtime create failed: exec: rc: no such file or directory", Trouble::WillNotStart),
            Trouble::WillNotStart(_)
        ));
        assert_eq!(
            trouble("Cannot connect to the Docker daemon", Trouble::NoDocker),
            Trouble::NoDocker("Cannot connect to the Docker daemon".into())
        );
    }
}
