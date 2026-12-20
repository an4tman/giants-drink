//! The player's shell: a container attached to a pseudo-terminal.

use std::io::{Read, Write};

use anyhow::{Context, Result};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::mpsc::UnboundedSender;

use crate::AppEvent;

pub struct Shell {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    pub container: String,
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }
}

impl Shell {
    pub fn spawn(rows: u16, cols: u16, image: &str, banner: Option<&str>, tx: UnboundedSender<AppEvent>) -> Result<Self> {
        let container = format!("giants-drink-{}", std::process::id());
        let pair = native_pty_system().openpty(size(rows, cols)).context("open pty")?;

        let mut cmd = CommandBuilder::new("docker");
        cmd.args([
            "run", "--rm", "-it",
            "--network", "none",
            // A fork bomb, a runaway loop or a greedy program stays inside the world: without
            // these the container shares all the memory and every processor of the host.
            // Memory alone does not keep the world usable: a fork bomb fills it with about 4,600
            // processes, and then nothing new can start, not even Jane's commands or the quit.
            // Each process costs about 220 KB, so 1024 of them stay well inside the memory.
            "--pids-limit", "1024",
            "--memory", "1g",
            "--memory-swap", "1g",
            "--cpus", "2",
            "--name", &container,
            "--hostname", "outpost",
            "-e", "TERM=xterm-256color",
        ]);
        if let Some(banner) = banner {
            // The second line of the login, written for this run.
            cmd.args(["-e", &format!("OUTPOST_BANNER={banner}")]);
        }
        cmd.arg(image);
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
                        if tx.send(AppEvent::ShellOutput(buf[..n].to_vec())).is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = tx.send(AppEvent::ShellExited);
        });

        Ok(Self { master: pair.master, writer, child, container })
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
        let _ = self.child.kill();
        let _ = std::process::Command::new("docker")
            .args(["rm", "-f", &self.container])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}
