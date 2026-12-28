# Status

*2026-12-28 · stage 0 done but for one check, stage 1 begun*

**Try it:** `cargo run --release` for the game; `python3 tools/lab/giant.py play sneeve` for a giant on its own.

**New**
- [001](tasks/001-testers-with-human-hands.md): simulated players make and correct mistakes much as a real one does; a new
  persona, the breaker. Results from before this do not compare with later ones.
- [003](tasks/003-ci.md): every push and proposed change is checked; `tools/check.sh` runs the same checks here.
- [002](tasks/002-fun-runs.md): fun runs. Players with a life of their own review their sessions, and critics of several companies
  compare them. Only Claude has passed the critics' check so far; GPT and Grok wait for credit.
- A fresh agent, told only "continue development", found the next step from these documents.

**Under way**

| Task | Branch | Where it is |
|---|---|---|
| [004](tasks/004-a-giant-made-and-checked.md) a giant made and checked | `worktree-agent-a0d988ccb0a395682` | Being built |

**Next:** [005](tasks/005-a-giant-stands-in-the-game.md), a giant stands in the ordinary game.

**Decided without the owner:** the place may lie to the player, but Jane answers a straight question truthfully.

**Went wrong:** scrolling was first counted as typing (001). The first check of the critics compared two things at once,
Jane and the opening scene, and its results were thrown away (002).

**Waiting for the owner:** OpenRouter credit for the rest of the critics' check. Nothing else waits for it. Always welcome: how a session felt.
