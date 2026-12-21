//! A test backend: the model is reached through the local `claude` command-line tool, on the
//! player's own Claude sign-in, in place of the Anthropic API. Switched on with
//! `GIANTS_DRINK_BACKEND=claude`. It exists so that the game can be played and tested without
//! API credits; the API remains the real backend.
//!
//! Three pieces:
//! - `complete`: one question, one answer (the scene writer and the designer).
//! - `Session`: Jane's conversation, one long-lived `claude` process fed a message per turn.
//! - the tool bridge: `claude` reaches Jane's tools through an MCP server, which is this same
//!   program started as `giants-drink mcp-bridge SOCKET`. The bridge passes each call over a
//!   Unix socket to the running game, which does the work and sends the result back.

use std::{
    io::{BufRead, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub fn enabled() -> bool {
    matches!(std::env::var("GIANTS_DRINK_BACKEND").as_deref(), Ok("claude") | Ok("local"))
}

fn program() -> String {
    std::env::var("GIANTS_DRINK_CLAUDE").unwrap_or_else(|_| "claude".into())
}

/// Options that make `claude` a bare model: none of its own tools, settings, memory or saved
/// sessions, and only the MCP servers named on the command line.
fn bare(command: &mut tokio::process::Command, system: &str, model: &str, effort: &str) {
    command
        .args(["-p", "--output-format", "stream-json", "--verbose"])
        .args(["--system-prompt", system, "--model", model, "--effort", effort])
        .args(["--tools", "", "--strict-mcp-config", "--setting-sources", "", "--no-session-persistence"])
        // Somewhere with no project files for it to pick up.
        .current_dir(std::env::temp_dir())
        .stderr(Stdio::null())
        .kill_on_drop(true);
}

/// What one reply amounted to.
#[derive(Debug, Default)]
pub struct Reply {
    pub text: String,
    pub model: String,
    pub output_tokens: u64,
    pub stop_reason: String,
    pub tool_calls: Vec<String>,
}

/// Folds one line of `claude`'s event stream into `reply`. Returns `Some` when the line is
/// the final result: `Ok` if the turn ended normally, `Err` with the reason if not.
pub fn absorb(line: &str, reply: &mut Reply) -> Option<Result<(), String>> {
    let event: Value = serde_json::from_str(line).ok()?;
    match event["type"].as_str()? {
        "assistant" => {
            let message = &event["message"];
            if let Some(model) = message["model"].as_str() {
                reply.model = model.to_string();
            }
            reply.output_tokens += message["usage"]["output_tokens"].as_u64().unwrap_or(0);
            for block in message["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => reply.text.push_str(block["text"].as_str().unwrap_or("")),
                    Some("tool_use") => reply.tool_calls.push(block["name"].as_str().unwrap_or("?").to_string()),
                    _ => {}
                }
            }
            None
        }
        "result" => {
            reply.stop_reason = event["stop_reason"].as_str().unwrap_or("").to_string();
            // The running count from the stream is partial; the result has the whole turn's.
            if let Some(total) = event["usage"]["output_tokens"].as_u64() {
                reply.output_tokens = total;
            }
            if event["is_error"].as_bool().unwrap_or(false) || event["subtype"].as_str() != Some("success") {
                let why = event["result"].as_str().or(event["subtype"].as_str()).unwrap_or("unknown error");
                return Some(Err(why.to_string()));
            }
            Some(Ok(()))
        }
        _ => None,
    }
}

/// One question, one answer.
pub async fn complete(system: &str, ask: &str, model: &str, effort: &str, limit: Duration) -> Result<Reply, String> {
    let mut command = tokio::process::Command::new(program());
    bare(&mut command, system, model, effort);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start `{}`: {error}", program()))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    stdin.write_all(ask.as_bytes()).await.map_err(|e| e.to_string())?;
    drop(stdin);
    let mut lines = BufReader::new(child.stdout.take().ok_or("no stdout")?).lines();
    let mut reply = Reply::default();
    let read = async {
        while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
            if let Some(end) = absorb(&line, &mut reply) {
                return end;
            }
        }
        Err("`claude` ended without a result".to_string())
    };
    tokio::time::timeout(limit, read).await.map_err(|_| "timed out".to_string())??;
    Ok(reply)
}

/// Jane's conversation: one `claude` process that is sent a message for each turn and runs
/// her tool calls itself, through the bridge.
pub struct Session {
    _child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
}

/// The name `claude` gives the bridge's tools: `mcp__jane__say` and so on.
pub const SERVER: &str = "jane";

impl Session {
    pub fn start(system: &str, model: &str, effort: &str, socket: &Path, tools: &[&str]) -> Result<Self, String> {
        let this_program = std::env::current_exe().map_err(|e| e.to_string())?;
        let servers = json!({ "mcpServers": { SERVER: {
            "command": this_program,
            "args": ["mcp-bridge", socket],
        }}});
        let allowed: Vec<String> = tools.iter().map(|tool| format!("mcp__{SERVER}__{tool}")).collect();
        let mut command = tokio::process::Command::new(program());
        bare(&mut command, system, model, effort);
        command
            .args(["--input-format", "stream-json", "--mcp-config", &servers.to_string()])
            .arg("--allowedTools")
            .arg(allowed.join(","));
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not start `{}`: {error}", program()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let lines = BufReader::new(child.stdout.take().ok_or("no stdout")?).lines();
        Ok(Self { _child: child, stdin, lines })
    }

    /// Sends one message and waits until the model has finished answering it, tool calls
    /// included.
    pub async fn turn(&mut self, text: &str) -> Result<Reply, String> {
        let message = json!({ "type": "user", "message": { "role": "user", "content": text } });
        self.stdin
            .write_all(format!("{message}\n").as_bytes())
            .await
            .map_err(|error| format!("`claude` has gone: {error}"))?;
        let mut reply = Reply::default();
        let started = Instant::now();
        loop {
            let line = tokio::time::timeout(Duration::from_secs(300), self.lines.next_line())
                .await
                .map_err(|_| format!("no answer from `claude` after {} s", started.elapsed().as_secs()))?
                .map_err(|e| e.to_string())?
                .ok_or("`claude` ended")?;
            if let Some(end) = absorb(&line, &mut reply) {
                end?;
                return Ok(reply);
            }
        }
    }
}

/// Where the game listens for tool calls from its bridge.
pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join(format!("giants-drink-{}.sock", std::process::id()))
}

/// The game's side of the bridge: for each call that arrives, run `handle(name, input)` and
/// send back its text and whether it was an error.
pub async fn serve_tools<F, Fut>(socket: PathBuf, handle: F)
where
    F: Fn(String, Value) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = (String, bool)> + Send,
{
    let _ = std::fs::remove_file(&socket);
    let Ok(listener) = tokio::net::UnixListener::bind(&socket) else { return };
    while let Ok((stream, _)) = listener.accept().await {
        let handle = handle.clone();
        tokio::spawn(async move {
            let (read, mut write) = stream.into_split();
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(call) = serde_json::from_str::<Value>(&line) else { break };
                let name = call["name"].as_str().unwrap_or_default().to_string();
                let (text, is_error) = handle(name, call["input"].clone()).await;
                let answer = json!({ "text": text, "is_error": is_error });
                if write.write_all(format!("{answer}\n").as_bytes()).await.is_err() {
                    break;
                }
            }
        });
    }
}

/// One tool as MCP describes it.
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

/// Answers one JSON-RPC message from `claude`. `None` for notifications, which get no reply.
pub fn answer(message: &Value, tools: &[ToolSpec], call: &mut dyn FnMut(&str, &Value) -> (String, bool)) -> Option<Value> {
    let id = message.get("id")?.clone();
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": message["params"]["protocolVersion"].as_str().unwrap_or("2024-11-05"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "giants-drink", "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools.iter().map(|tool| json!({
            "name": tool.name,
            "description": tool.description,
            "inputSchema": tool.schema,
        })).collect::<Vec<_>>() }),
        "tools/call" => {
            let params = &message["params"];
            let (text, is_error) = call(params["name"].as_str().unwrap_or_default(), &params["arguments"]);
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
        }
        method => {
            return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("no such method: {method}") } }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// The bridge itself: `giants-drink mcp-bridge SOCKET`, started by `claude`. Speaks MCP on
/// its standard input and output, and passes each tool call to the game over the socket.
pub fn bridge(socket: &str, tools: &[ToolSpec]) -> std::io::Result<()> {
    let mut game: Option<std::io::BufReader<std::os::unix::net::UnixStream>> = None;
    let mut call = |name: &str, input: &Value| -> (String, bool) {
        let mut attempt = || -> std::io::Result<(String, bool)> {
            if game.is_none() {
                game = Some(std::io::BufReader::new(std::os::unix::net::UnixStream::connect(socket)?));
            }
            let stream = game.as_mut().expect("just connected");
            let request = json!({ "name": name, "input": input });
            stream.get_mut().write_all(format!("{request}\n").as_bytes())?;
            let mut line = String::new();
            stream.read_line(&mut line)?;
            let answer: Value = serde_json::from_str(&line)?;
            Ok((answer["text"].as_str().unwrap_or_default().to_string(), answer["is_error"].as_bool().unwrap_or(false)))
        };
        attempt().unwrap_or_else(|error| (format!("The game could not be reached: {error}"), true))
    };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(reply) = answer(&message, tools, &mut call) {
            writeln!(stdout, "{reply}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Vec<ToolSpec> {
        vec![ToolSpec { name: "say", description: "speak", schema: json!({ "type": "object" }) }]
    }

    #[test]
    fn the_bridge_lists_tools_and_passes_calls_on() {
        let mut seen = Vec::new();
        let mut call = |name: &str, input: &Value| {
            seen.push((name.to_string(), input.clone()));
            ("shown".to_string(), false)
        };
        let list = answer(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }), &tools(), &mut call).unwrap();
        assert_eq!(list["result"]["tools"][0]["name"], "say");
        let called = answer(
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "say", "arguments": { "text": "hi" } } }),
            &tools(),
            &mut call,
        )
        .unwrap();
        assert_eq!(called["result"]["content"][0]["text"], "shown");
        assert_eq!(called["result"]["isError"], false);
        assert_eq!(seen, [("say".to_string(), json!({ "text": "hi" }))]);
    }

    #[test]
    fn notifications_get_no_reply_and_unknown_methods_an_error() {
        let mut call = |_: &str, _: &Value| (String::new(), false);
        assert!(answer(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), &tools(), &mut call).is_none());
        let unknown = answer(&json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list" }), &tools(), &mut call).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
    }

    #[test]
    fn a_reply_is_gathered_from_the_event_stream() {
        let mut reply = Reply::default();
        assert!(absorb(r#"{"type":"system","subtype":"init"}"#, &mut reply).is_none());
        assert!(absorb(r#"{"type":"assistant","message":{"model":"m","usage":{"output_tokens":4},"content":[{"type":"text","text":"po"},{"type":"tool_use","name":"mcp__jane__say"}]}}"#, &mut reply).is_none());
        assert!(absorb(r#"{"type":"assistant","message":{"usage":{"output_tokens":2},"content":[{"type":"text","text":"ng"}]}}"#, &mut reply).is_none());
        assert_eq!(absorb(r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","usage":{"output_tokens":9}}"#, &mut reply), Some(Ok(())));
        assert_eq!((reply.text.as_str(), reply.output_tokens, reply.tool_calls.len()), ("pong", 9, 1));
        let failed = absorb(r#"{"type":"result","subtype":"error_during_execution","is_error":true,"result":"limit reached"}"#, &mut Reply::default());
        assert_eq!(failed, Some(Err("limit reached".to_string())));
    }
}
