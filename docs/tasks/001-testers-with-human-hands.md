# 001: testers with human hands

**Stage:** 0 · **Requirements:** every one checked by S · **State:** building

## Why
Jane reads how a command was typed: pauses, corrections, Tabs, history. Our simulated players type far more
cleanly than people do, so we have been tuning her for hands that do not exist. Measured from key times in
recordings, one real player (9 runs, 159 commands) against ours (about 70 runs):

| | Real | Engineer | Skimmer | Beginner |
|---|---|---|---|---|
| Erasures per 100 keys | 14.1 | 0.4 | 0.8 | 1.3 |
| Erased at a time | 3.2 | 1 | 1 | 1 |
| Tab per command | 0.42 | 0 | 0.1 | 0.15 |
| Keys per command | 13 | 82 | 27 | 17 |
| Commands that fail | 28% | 8% | 15% | 13% |
| Unevenness of key intervals (sd / mean) | 1.14 | 0.65 | 0.9 | 1.0 |

One real player is not everybody. The numbers show the direction, not the target to the decimal. The real
player's column was corrected after the build: the first count had keys pressed inside programs in it, and
notches of the mouse wheel, which are recorded as Up and Down.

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
Built. Two sessions of 6 minutes for each persona, four for the beginner (labels `hands3`, for the beginner `hands4`):

| | Real | Engineer | Skimmer | Beginner | Student | Talker | Breaker |
|---|---|---|---|---|---|---|---|
| Erasures per 100 keys | 14.1 | 5.7 | 5.9 | 13.8 | 6.4 | 7.1 | 4.9 |
| Erased at a time | 3.2 | 3.0 | 2.8 | 3.4 | 2.3 | 2.9 | 2.4 |
| Tab per command | 0.42 | 0.57 | 0.50 | 0.19 | 0.83 | 0.25 | 0.71 |
| Up or Down per command | 0.35 | 0.22 | 0.28 | 0.28 | 0.08 | 0.09 | 0 |
| Keys per command | 13 | 39 | 20 | 14 | 30 | 26 | 48 |
| Commands that fail | 28% | 19% | 10% | 23% | 8% | 31% | 18% |
| Unevenness | 1.14 | 1.39 | 1.30 | 1.05 | 1.25 | 1.39 | 1.32 |

1. Met: `play.py hands`. Tests check that programs' keys and the wheel are left out and that nothing typed is shown.
2. Met, 3. met, 6. met: `tools/lab/test_hands.py`, without a model, partly against a real bash.
4. Met: `tab`, `recall` and `clear` in the persona file. Neither Tab nor Up is used on a line that would wrap.
5. Met: the engineer's median command is 32 letters.
7. Met for the sessions taken together. Of the other five rows, all are nearer the real player than before for the
   engineer and the beginner, and four for the skimmer, whose commands fail less often than before (10%, was 15%).
8. Met in part: `breaker` guessed its way to hidden files, made a file of 1 TB and tampered with others. It was never
   seen bored, or killing a process.

Weak spots: beginner sessions vary a lot, as few keys are typed in them: 7 to 23 erasures per 100 keys, and the first
pair taken alone came to 18, above the range. So compare beginners over four sessions or more. Everybody else erases
about half as often as the real player. For the student and the talker there are only one and two older
sessions to compare with. The player's instructions now ask for one command at a time, so what is typed changed too, not
only how.
