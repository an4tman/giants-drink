# 004: a giant made for this player, and checked

**Stage:** 1 · **Requirements:** 2.3, 6.1, 6.2, 6.3, 7.4 · **State:** building

## Why
Giants exist only in the lab: written by hand-fed prompt for a simulated player and tried by somebody. In the game
they have to be made by themselves, for whoever is playing, and a faulty one must never reach them. In the prototype
several could be neither won nor beaten.

## Done when
1. While someone plays, the game now and then reads from its own recording what they have handled, each point with the
   command that shows it, and whether that is enough to make a giant for them. Nothing of this shows in play. What
   was learned is kept with the machine, so a returning player is not measured again from nothing.
2. When it is enough, a giant is written in the background, for this player, as a scene for the living machine
   and not for a new one. It takes nothing away that the player or the ledger's open challenges need.
3. Before it counts as ready it is tried on a scratch copy, by the program and out of the player's sight: honest moves by its
   rules all lose; with its cheat stopped it concedes and stands aside; it starts, runs as the player's own user, and
   leaves the shell usable. One that fails is dropped with the reason in the recording, and a new one is written, at most
   twice.
4. What the check knows about stopping the cheat never reaches Jane, the player's machine or the designer.
5. A beginner's session makes none until play has shown enough. In 3 simulated sessions each: the engineer's is ready
   within 15 minutes, the beginner's first 10 minutes make none.
6. It can be switched off, and the recording says what each of these calls took in tokens.
7. `giants-drink try giant ...` makes and checks one without playing, for the lab.

## Out of scope
Putting the giant in front of the player, what is behind it, the ledger: task 005. Until then a ready giant is only kept.

## Good to know
- Design and hard limits: `docs/GIANT.md`. The lab's version: `tools/lab/giant.py`, prompts `tools/lab/prompts/giant.txt`,
  `giant-host.txt`, `measure.txt` (its verdict tends to say how a giant might be beaten, so the writer never sees that part).
- Background work and scratch builds exist: scenes written ahead (`src/jane/scene.rs`), the designer (`src/jane/design.rs`),
  the ledger and player page (`src/jane/memory.rs`), the kept machine (`src/machine.rs`).
- In ordinary play every call is paid by the player. Prefer checks a program can do over calls to a model, and say
  what a ready giant costs.
- A copy of the living machine may hold what the player typed: it stays on this computer and is removed after the check.
- The three giants in `tools/lab/giants/` are for testing the checks: a good one passes, and one with its concession taken out fails.
- The owner plays giants. Nothing in reports, commit messages or documents says how one is beaten.

## Result
