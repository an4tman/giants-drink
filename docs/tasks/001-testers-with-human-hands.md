# 001: testers with human hands

**Stage:** 0 · **Requirements:** every one checked by S · **State:** building

## Why
Jane reads how a command was typed: pauses, corrections, Tabs, history. Our simulated players type far more
cleanly than people do, so we have been tuning her for hands that do not exist. Measured from key times in
recordings, one real player (10 runs, 165 commands) against ours (about 70 runs):

| | Real | Engineer | Skimmer | Beginner |
|---|---|---|---|---|
| Erasures per 100 keys | 9.6 | 0.4 | 0.8 | 1.3 |
| Erased at a time | 3.0 | 1 | 1 | 1 |
| Tab per command | 0.5 | 0 | 0.1 | 0.15 |
| Keys per command | 19 | 82 | 27 | 17 |
| Commands that fail | 28% | 8% | 15% | 13% |
| Unevenness of key intervals (sd / mean) | 1.4 | 0.65 | 0.9 | 1.0 |

One real player is not everybody, and arrow keys and keys pressed inside programs are mixed into the real
numbers. They show the direction, not the target to the decimal.

## Done when
1. `play.py hands FOLDER_OR_LABEL...` prints these numbers for any recordings, side by side, counting only keys
   typed at the shell prompt. It prints statistics only, never what was typed.
2. The hands make the mistakes people make: the key beside, letters swapped, doubled or missed, a space missed or
   late. Some are seen at once, some several letters later (and erased back to), some not at all.
3. Typing comes in bursts, with pauses between words and before symbols, in place of one even beat.
4. Players who would do so finish names with Tab, fetch earlier commands with Up, and now and then clear a line and
   start again. How much of each belongs to the persona file.
5. Players work in steps a person would type. The engineer's median command is under 40 keys.
6. Hands are tested without a model: with every mistake noticed, what arrives on the line is what was meant.
7. In 2 sessions of each persona, erasures per 100 keys are between 4 and 14, higher for the beginner than for
   the engineer, and at least 3 of the other rows are nearer the real player than before.
8. A new persona, `breaker`: enjoys finding out what a program does when it is not used as intended; tries odd
   input, kills processes, edits what it can, goes around things, and tells it straight when it is bored.

## Out of scope
Jane's prompt and anything under `src/`. How she takes the new hands is for the playtest to say.

## Good to know
- `tools/lab/play.py`: `act` (typing), `settle` (pauses), `NEIGHBOURS`, `persona`; persona files in `tools/lab/players/`; the
  player's instructions in `tools/lab/prompts/player.txt`.
- The model decides what to type; the hands decide how. Tab completes only what exists, so what the shell made of it has
  to be looked at before going on.
- Ctrl-C and history keys are already possible for the model but hardly used.
- Earlier results were made with the old hands. Compare builds only within the same hands.

## Result
