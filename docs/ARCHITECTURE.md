# How it works

"Jane" is a label used in the code and the documents; in the game she has no name.

- **Today the place is a container** running Linux, with no network. Commands run in it and the model changes it
  from inside. That is how things are built now, not a limit on what the place may be: see goal 5 and stage 5.
- **Jane sits above it.** She sees the screen and how each command was typed, and acts through tools: run a
  command as root in the container, speak through the avatar, suggest a command, ask for a design, keep the ledger.
- **She never holds up the prompt.** Model calls run beside the player's input.
- **The avatar is drawn over the terminal**, which is emulated inside the program, so it cannot damage the shell's output.
- **The model is behind a provider boundary** (`src/jane/model.rs`, `src/local.rs`), so that others can be added.

## The parts

| File | Role |
|---|---|
| `src/shell.rs` | Starts the player's container (no network) on a pseudo-terminal |
| `src/machine.rs` | The machine that is kept: its file, its lock, starting and stopping it, and what was running (`src/running.pl`) |
| `src/term.rs` | Paints the `vt100` emulator's grid into the Ratatui frame, and the note shown while scrolled back |
| `src/keys.rs` | Encodes key presses as terminal bytes; decides where paging keys and the wheel go |
| `src/sprite.rs` | Her avatar: pixel compositing, movement, growth and speech bubble, drawn over the terminal |
| `src/sprites.rs` | Reads the sprite file |
| `assets/jane.sprites` | Her forms, faces and growth order, as editable text |
| `src/gallery.rs` | The gallery, and the screen dumps used for snapshots |
| `tools/cells_to_png.py` | Renders a screen dump to a PNG, half-blocks drawn exactly |
| `src/jane.rs` | Her loop ("Jane" is a label in the code only): screen in, `world_exec` / `say` tool calls out |
| `src/jane/brain.rs` | Her conversation with the model: turns, what is kept when one fails, the handover, and taking it up again on the next visit |
| `src/jane/design.rs` | The designer: one slow call that plans the next challenge and says where it sits in its chapter |
| `src/jane/memory.rs` | The machine's ledger of challenges, and the page about the player that outlives it |
| `src/ghost.rs` | Her suggestions: ghost text and a Tab chip on the empty command line |
| `src/digest.rs` | Prompt marks and the per-command input digest she reads |
| `src/record.rs` | The run recording: header, asciicast and event log, written off the UI thread |
| `world/Dockerfile` | The machine's starting state |
| `world/rootfs/` | The opening scene's planted files, copied over the image's root |

She sees the visible screen after each Enter, once output has been quiet for 700 ms.
With it comes a digest of how each command was typed (time to the first key, time typing,
erasures, Tabs, history recalls, abandoned lines, exit status, time since the previous command).
She is also woken when the player sits idle at a prompt, but idle time never earns an answer: the game
refuses a suggestion made on such a turn unless its stated `reason` is `teaching`, and refuses
`failed_repeatedly` unless three of the last five commands really failed. Her `suggest` tool puts one command as ghost
text on the player's empty command line while her bubble explains it; Tab types it in (without running it), any other key
dismisses it, and Tab is ordinary completion whenever no suggestion shows. Exit statuses and command text come
from OSC 133 marks that the world's `.bashrc` adds to the prompt (`PS1`, `PS0`,
`PROMPT_COMMAND`); with an image that lacks them the game still runs, with a thinner digest.
She acts as root in the container through `docker exec`; the player never sees those commands.

## Scenes, chapters and memory

- Each new machine plays in a scene written for it alone: at startup the model writes a premise, a login
  notice and a build script, and the game plants them in a blank machine (`giants-drink-world:blank`,
  or `GIANTS_DRINK_BLANK_IMAGE`) before the prompt appears. What makes each scene
  different is three words drawn at random from the dictionary in the world image
  (`/usr/share/dict/words`), given to the writer as a place to start; there is no list of topics.
  The last six premises are kept, a line each, in `premises.log` beside the runs so that they are
  not repeated. The designer of later challenges gets three words of its own, and the tricks it
  has already used on this player (`tricks.log`). `tools/lab/lab.py` is the rig these prompts were
  compared with: it writes scenes from several candidate prompts and has blind judges score them
  and group the ones that are alike.
- There is no ending. The game keeps a record of the challenges on a machine and how each one ended, and
  they group into chapters: one opens a question about the machine, others deepen it, and after about
  three finished ones comes a turn that changes the machine for good and opens a larger question.
- She keeps one page about the player between runs: how they work, what they know and enjoy, how they
  like to be helped. It is `player.md`, beside the runs, plain text of at most 200 words, and yours: read
  it, correct it, or delete it. With `new` as well, you are a stranger again. She rewrites it as she plays, is told that it may
  be out of date or about someone else, and is told to leave out secrets and personal details. It goes
  to the model as part of her prompt and with each design, and is kept even when recording is off.

## The machine that is kept

- One machine is kept, as a stopped container (`giants-drink-kept-…`). What the game knows of it is in
  `machine.json` beside the runs: the container's name, the scene, the challenges, what was running and
  her conversation, which **holds what the screen showed, so also anything secret you typed**. It is
  saved after each of her turns, so a crash or a power cut costs little, and it is kept even when
  recording is off. A second game started at the same time gets a machine of its own that is thrown away.
  If the container is gone or will not start the game says so and makes a new one. A machine takes disk
  space for as long as it is kept, and docker sets no limit to it.
- The machine is off between plays: files stay, processes do not. At each start the game runs
  `/etc/rc.local` in it as root, if there is one; its output is in `/var/log/boot.log`. If something that
  was running is still missing after that, she gets one turn, of at most a minute, to put it right
  before the prompt appears; if not, the prompt is there at once.
- `GIANTS_DRINK_NO_JANE`, `GIANTS_DRINK_DEMO` and the hand-made scene use a machine that is thrown away
  and never touch the kept one.

## Recordings

- Every run is recorded to `~/.local/share/giants-drink/runs/<YYYYMMDD-HHMMSS>/` (under
  `$XDG_DATA_HOME` if set; `GIANTS_DRINK_RUNS` picks another folder, `GIANTS_DRINK_NO_RECORD=1`
  turns it off): `meta.json` (model, prompt variant and full prompt, commit, terminal size,
  image), `screen.cast` (the shell output; `asciinema play screen.cast` replays it) and
  `events.jsonl` (every key press, wheel notch, paste and resize, each observation sent to her, her replies
  with latency and tokens, her tool calls and their results). **Recordings contain everything
  typed, including anything secret you type or paste. They stay on this machine; nothing
  uploads them.**

## Settings

- `GIANTS_DRINK_NO_JANE=1` runs without her (no API use).
- `GIANTS_DRINK_DEMO=1` shows the avatar at once with a canned line, and offers a canned
  suggestion (`ls -a`) on the first empty prompt.
- `GIANTS_DRINK_IMAGE` picks the container image (default `giants-drink-world`).
- `GIANTS_DRINK_MODEL` picks the model (default `claude-opus-5-5`).
- `GIANTS_DRINK_DESIGN_MODEL` picks the model for the `design` tool, the slower high-effort call that plans each challenge (default: the same model).
- `GIANTS_DRINK_SCENE=stock` uses the hand-made scene in the default image instead; so does a run
  with no credentials or with her switched off. `GIANTS_DRINK_SCENE_EFFORT` (`low`, `medium`, `high`;
  default `low`) trades a longer start for a more worked-out scene.
- `GIANTS_DRINK_PROMPT` picks her prompt: `short` (the default, `src/prompts/jane.txt`), `long`
  (the earlier one, `jane-long.txt`, kept word for word for comparison) or `forks` (the long one plus
  the experimental forks and noticing-aloud section). `meta.json` names the one in use.
- `GIANTS_DRINK_STALL_SHORT` / `GIANTS_DRINK_STALL_LONG` (seconds, default 25 / 120) set when
  an idle player wakes her: the short wait when three or more of their last five commands failed,
  the long one otherwise (half of it before their first command). In the recorded runs that line parts the beginner, who was helped by being
  asked after early, from the capable player, who was thinking.
- `GIANTS_DRINK_HANDOVER_TOKENS` (default 120000) is the size at which her conversation is handed
  over: she writes a note to herself and carries on in a new conversation that starts from it, so a
  session can run for as long as the player likes. The note is in the recording (`handover`).

## Tools for development

- `tools/check.sh` runs every check that a change has to pass, and `tools/check.sh lint test` only those named: format, lint,
  test, build, machine (both images build, start and answer as the game expects; needs docker), python (two minutes),
  dependencies (known vulnerabilities, and licences that do not fit ours: `deny.toml`). GitHub runs the same script on
  every push and proposed change (`.github/workflows/checks.yml`); a proposal that touches documents alone skips the
  heavy ones. The versions of Rust and of the programs it fetches are pinned in the script.
- `git config blame.ignoreRevsFile .git-blame-ignore-revs` makes `git blame` skip commits that only change formatting.
- `tools/lab/play.py` measures play itself: a small model with a persona (`tools/lab/players/`) sits at
  the real game in a private tmux, sees only the screen, types, dawdles, and leaves when bored.
  `play.py run --bin target/release/giants-drink --persona engineer,beginner --runs 2 --label NAME`
  plays sessions (more builds or `--env` settings under more labels); `report NAME,OTHER` puts their
  numbers side by side, `judge NAME,OTHER` has blind judges read and score the transcripts, and
  `show SESSION` prints one, also of a real run folder. It uses the `claude` tool, never the paid API.
  After a session the player, in character, writes a short review of it. `tools/lab/lives/` has personas with
  a life, for fun runs; `--player company/model --limit DOLLARS` has another company's model play.
- `tools/lab/fun.py` asks critics, models of several companies (`tools/lab/critics.json`), which of two
  sessions they would rather have played: `check` finds out who can tell a session from a copy of it spoiled by
  lines of hers that explain, praise and tell, `compare` puts two builds side by side, `mark` lets a person mark the moments of a session they played
  and `agree` says how often each critic agrees with them. Other companies' models are reached through
  OpenRouter (`tools/lab/openrouter.py`): the key is in `~/.config/giants-drink/openrouter.key`, a run stops at
  its `--limit`, and what was spent is in `tools/lab/out/play/spent.jsonl`. Without a key the rest works.
- `python3 tools/lab/test_lab.py` tests these tools, without a model or the network.
- `tools/lab/hands.py` is how those players type: slips and going back for them, an uneven beat, Tab, Up, a line
  begun again; the persona file says how much of each. `play.py hands WHAT...` counts the same things in any
  recordings, side by side, without showing what was typed. `python3 tools/lab/test_hands.py` tests both,
  against a real bash and without a model.
- `giants-drink try scene|ahead|lines` prints what the models write (a scene with its candidates, or
  the loading lines) without starting a game; `try design PLAYER STATE [EVENTS.jsonl]` does the same for
  a design, as if the challenges recorded in that run's `events.jsonl` had come before it.
- `cargo run -- loading` previews the loading screen without a model call (`b` marks the scene as
  written, `r` starts again with another order of lines, any other key leaves). In a real start its log lines are
  written for that run by the small model (`GIANTS_DRINK_FAST_MODEL`, default `claude-haiku-5-5`)
  (20 lines, the first six left out as the ones every list opens with); the `WORK` list in `src/loading.rs` is the fallback if they are not
  back within eight seconds.
- `GIANTS_DRINK_BACKEND=claude` is a test backend: every model call goes through the local
  `claude` command-line tool (Claude Code, on your own Claude sign-in) in place of the Anthropic
  API, so the game can be played and tested without API credits. Her tools reach it through a
  small MCP bridge (`giants-drink mcp-bridge`, started by `claude` itself; see `src/local.rs`).
  Same prompts, same tools, same recordings; timings and token counts are not comparable with
  the API's, and it draws on your plan's usage limits.
- `cargo run -- gallery` shows her sprites and movement with no container and no API use.
- Sprites are read from `GIANTS_DRINK_SPRITES`, else `assets/jane.sprites` in the current
  directory, else the copy built into the program. They are half-block pixel art (two
  pixels per cell, true colour); the format is described at the top of the file.
- To see the art as a picture: `p` in the gallery writes the screen to a `.cells` file in
  the temp directory, and `cargo test snapshots -- --ignored` writes the sheet, growth
  stages, moods and bubbles to `target/snapshots`. `python3 tools/cells_to_png.py FILE...`
  (needs Pillow) turns them into PNGs.
- Her actions are logged to `giants-drink-jane.log` in the system temp directory.
