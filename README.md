# Giant's Drink

A terminal with something living in it. You get what looks like an ordinary shell on a small Linux
machine. A presence without a name watches how you work, changes the machine around you, and in her
own time shows herself. What she puts in front of you is made for you as you play, what you do has
consequences, and anything that works is a solution.

It is early: it plays, and it is changing quickly. Linux only for now.

## Run

You need Rust, Docker, and an Anthropic account; playing uses your own API credit.

```sh
docker build -t giants-drink-world world && docker build --target blank -t giants-drink-world:blank world   # once
ant auth login                             # or set ANTHROPIC_API_KEY
cargo run --release
```

- `F12` quits. So does exiting the shell, or closing the terminal.
- Your machine is kept. Quitting switches it off, and the next `cargo run` switches it on again: your
  files, your shell's history, what she has built and all she remembers are there, and what was running
  is started again. `cargo run -- new` starts a new machine; it asks first, because the old one is
  removed with everything in it.
- The mouse wheel and `PageUp` / `PageDown` scroll back through the shell's output (so do
  `Shift+PageUp` / `Shift+PageDown`); typing returns to the bottom. In a full-screen program such
  as `less`, `man` or `vim` they go to the program instead.
- The game takes the mouse for this, so it does its own text selection: drag to select, double-click
  a word, triple-click a line. The text (her bubbles included) is copied on release to the
  clipboard and the primary selection through OSC 52, which Alacritty, kitty, foot, WezTerm and tmux
  act on. In a terminal without OSC 52, hold `Shift` for the terminal's own selection; pasting with
  the middle button also needs `Shift`.

## What it keeps, and where

Everything is in `~/.local/share/giants-drink/runs/` (under `$XDG_DATA_HOME` if set), on your computer. What
is on the game's screen goes to the model as you play; nothing else is uploaded.

- **`machine.json`** and a stopped container: your machine, and her conversation, which **holds what the
  screen showed, so also anything secret you typed**. Kept even when recording is off.
- **`player.md`**: her page about you, at most 200 words. Read it, correct it, or delete it.
- **One folder a run**: a recording of **everything typed, including anything secret you type or paste**.
  `GIANTS_DRINK_NO_RECORD=1` turns recordings off.

## More

- [Goals and requirements](docs/GOALS.md), [roadmap](docs/ROADMAP.md) and [decisions](docs/DECISIONS.md)
- [How it works](docs/ARCHITECTURE.md), with all settings and the test tools
- [How it is developed](docs/PROCESS.md)

## Licence

Copyright (C) 2026 Kris Webber.

This program is free software: you can redistribute it and/or modify it under the terms of
the GNU General Public License as published by the Free Software Foundation, either version
3 of the License, or (at your option) any later version. It comes with no warranty. The full
text is in [LICENSE](LICENSE). The licence covers everything in this repository: the code,
the prompts and the sprites.

The name "Giant's Drink" is borrowed with affection from Orson Scott Card's
Ender books. This is an unofficial homage, not affiliated with or endorsed by the author or
his publishers, and the licence above grants no rights in that name.
