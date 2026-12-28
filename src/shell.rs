//! The player's shell: a container attached to a pseudo-terminal.

use std::io::{Read, Write};

use anyhow::{Context, Result};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use ratatui::layout::Rect;
use tokio::sync::mpsc::Sender;

use crate::{AppEvent, machine};

pub struct Shell {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    pub container: String,
    /// The machine is switched off at the end and not removed.
    pub kept: bool,
    /// The player's shell has been let start.
    pub released: bool,
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }
}

/// How a machine is made, whatever is played on it.
pub const LIMITS: [&str; 12] = [
    "--network",
    "none",
    // A fork bomb, a runaway loop or a greedy program stays inside the world: without
    // these the container shares all the memory and every processor of the host.
    // Memory alone does not keep the world usable: a fork bomb fills it with about 4,600
    // processes, and then nothing new can start, not even Jane's commands or the quit.
    // Each process costs about 220 KB, so 1024 of them stay well inside the memory.
    "--pids-limit",
    "1024",
    "--memory",
    "1g",
    "--memory-swap",
    "1g",
    "--cpus",
    "2",
    // Docker otherwise keeps all that the shell ever prints, which for `yes` is a full disk.
    "--log-driver",
    "none",
];

impl Shell {
    /// A new machine: `named`, to be kept, or one that is thrown away afterwards. Until its
    /// scene is built even the first kind is not worth keeping, so `kept` starts out false.
    pub fn new_machine(area: Rect, image: &str, hostname: &str, wait: bool, named: Option<&str>, tx: Sender<AppEvent>) -> Result<Self> {
        let container = named.map_or_else(|| format!("giants-drink-{}", std::process::id()), str::to_string);
        let mut args = vec!["run", "-it"];
        if named.is_none() {
            args.push("--rm");
        }
        args.extend(LIMITS);
        args.extend(["--name", &container, "--hostname", hostname, "-e", "TERM=xterm-256color"]);
        if wait {
            // The shell holds off until the game has built this run's scene.
            args.extend(["-e", "OUTPOST_WAIT=1"]);
        }
        args.push(image);
        Self::spawn(area, &args, &container, tx, !wait)
    }

    /// The kept machine, once it has been started. Its shell is still waiting.
    pub fn kept_machine(area: Rect, container: &str, tx: Sender<AppEvent>) -> Result<Self> {
        let mut shell = Self::spawn(area, &["attach", container], container, tx, false)?;
        shell.kept = true;
        Ok(shell)
    }

    fn spawn(area: Rect, args: &[&str], container: &str, tx: Sender<AppEvent>, released: bool) -> Result<Self> {
        let pair = native_pty_system().openpty(size(area.height, area.width)).context("open pty")?;
        let mut cmd = CommandBuilder::new("docker");
        cmd.args(args);
        let child = pair.slave.spawn_command(cmd).context("start docker")?;
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader().context("pty reader")?;
        let writer = pair.master.take_writer().context("pty writer")?;
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.blocking_send(AppEvent::ShellOutput(buf[..n].to_vec())).is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = tx.blocking_send(AppEvent::ShellExited);
        });

        Ok(Self { master: pair.master, writer, child, container: container.into(), kept: false, released })
    }

    pub fn write(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        let _ = self.master.resize(size(rows, cols));
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        // The machine first: the shell in it is told of the end, where a client that has gone
        // would tell it nothing.
        if self.kept {
            machine::stop(&self.container, self.released);
        } else {
            machine::remove(&self.container);
        }
        let _ = self.child.kill();
    }
}
