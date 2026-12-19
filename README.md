# Giant's Drink

A terminal with something living in it. The player gets what looks like an ordinary shell.
Jane, a model watching from above, studies how they work, reshapes the machine and
eventually shows herself.

This is a spike: it proves the stack, not the game.

## Run

```sh
docker build -t giants-drink-world world   # once
ant auth login                             # or set ANTHROPIC_API_KEY
cargo run
```

- `F12` quits. So does exiting the shell.
- `Shift+PageUp` / `Shift+PageDown` scroll back.
- `GIANTS_DRINK_NO_JANE=1` runs without the model (no API use).
- `GIANTS_DRINK_DEMO=1` shows the avatar at once with a canned line.
- `GIANTS_DRINK_MODEL` picks the model (default `claude-opus-5-5`).
- Jane's actions are logged to `giants-drink-jane.log` in the system temp directory.

## How it fits together

| File | Role |
|---|---|
| `src/shell.rs` | Starts the player's container (no network) on a pseudo-terminal |
| `src/term.rs` | Paints the `vt100` emulator's grid into the Ratatui frame |
| `src/keys.rs` | Encodes key presses as terminal bytes |
| `src/sprite.rs` | Jane's avatar and speech bubble, drawn over the terminal |
| `src/jane.rs` | Jane's loop: screen in, `world_exec` / `say` tool calls out |
| `world/Dockerfile` | The machine's starting state |

Jane sees the visible screen after each Enter, once output has been quiet for 700 ms.
She acts as root in the container through `docker exec`; the player never sees those commands.
