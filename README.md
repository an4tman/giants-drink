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
- `GIANTS_DRINK_IMAGE` picks the container image (default `giants-drink-world`).
- `GIANTS_DRINK_MODEL` picks the model (default `claude-opus-5-5`).
- `cargo run -- gallery` shows Jane's sprites and movement with no container and no API use.
- Sprites are read from `GIANTS_DRINK_SPRITES`, else `assets/jane.sprites` in the current
  directory, else the copy built into the program. They are half-block pixel art (two
  pixels per cell, true colour); the format is described at the top of the file.
- To see the art as a picture: `p` in the gallery writes the screen to a `.cells` file in
  the temp directory, and `cargo test snapshots -- --ignored` writes the sheet, growth
  stages, moods and bubbles to `target/snapshots`. `python3 tools/cells_to_png.py FILE...`
  (needs Pillow) turns them into PNGs.
- `GIANTS_DRINK_PROMPT=forks` adds the experimental forks and noticing-aloud section to
  Jane's prompt. Without it she runs the playtested baseline.
- Jane's actions are logged to `giants-drink-jane.log` in the system temp directory.

## How it fits together

| File | Role |
|---|---|
| `src/shell.rs` | Starts the player's container (no network) on a pseudo-terminal |
| `src/term.rs` | Paints the `vt100` emulator's grid into the Ratatui frame |
| `src/keys.rs` | Encodes key presses as terminal bytes |
| `src/sprite.rs` | Jane's avatar: pixel compositing, movement, growth and speech bubble, drawn over the terminal |
| `src/sprites.rs` | Reads the sprite file |
| `assets/jane.sprites` | Her forms, faces and growth order, as editable text |
| `src/gallery.rs` | The gallery, and the screen dumps used for snapshots |
| `tools/cells_to_png.py` | Renders a screen dump to a PNG, half-blocks drawn exactly |
| `src/jane.rs` | Jane's loop: screen in, `world_exec` / `say` tool calls out |
| `world/Dockerfile` | The machine's starting state |
| `world/rootfs/` | The opening scene's planted files, copied over the image's root |

Jane sees the visible screen after each Enter, once output has been quiet for 700 ms.
She acts as root in the container through `docker exec`; the player never sees those commands.
