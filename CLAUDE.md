# Giant's Drink

A game that opens as an ordinary terminal and is run by a model, which may turn it into something else. "Jane" is our working name for her; nothing the player or the
model reads gives her a name.

**Before any development, read `docs/PROCESS.md`.** The main session is the orchestrator described there. It
says what to do next, who does it, and what waits for the owner. `docs/STATUS.md` says where things stand. Then `docs/GOALS.md` (what for),
`docs/ROADMAP.md` (what next), `docs/DECISIONS.md` (what is settled), `docs/ARCHITECTURE.md` (how it works).

- Test: `cargo test`. Everything GitHub checks: `tools/check.sh`. Build: `cargo build --release`. Play for free on a Claude plan: `GIANTS_DRINK_BACKEND=claude`.
- Whole-session playtests: `tools/lab/play.py --help`. Giants by hand: `tools/lab/giant.py play NAME`.
- Docker, tmux, the `claude` tool and git worktrees need to run outside the command sandbox.
- Stage files by name; `git add -A` would pick up sandbox placeholders.
