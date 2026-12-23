# Giant's Drink: goal, requirements and draft roadmap

Status: written 2026-12-19 after the first spike; the direction was revised 2026-12-23 after a
review of every recorded run (see "Direction" below, which wins where the two disagree).

## Direction (agreed 2026-12-23)

The replays showed a strong start and little after it: ten challenges were designed across
seven runs and only one run shows any being finished. What was agreed:

1. **Play is indefinite.** There is no ending and no win screen. Challenges group into
   chapters: some open a question about the machine, some deepen it, and every few there is a
   turn, where what the player does changes the machine for good and opens something larger.
2. **Jane is patient.** Silence is not a request for help. Time alone never unlocks an answer;
   asking does, and so does failing at the same thing again and again. Newcomers being taught
   are the exception.
3. **Jane remembers the player** from one run to the next, in one page the player can read,
   edit or delete.
4. **Jane does not forget by accident.** A turn that fails keeps what it did, and a long
   session is carried over to a fresh conversation by a note she writes herself.
5. **Prompts are short and do not lead.** No example puzzles, no topic lists. Jane's own prompt
   follows the scene writer's and the designer's.
6. **Changes are judged by play.** A simulated player plays whole sessions of the real game;
   what counts is challenges finished, answers given away, and when and why the player leaves.

7. **She has no name** (2026-12-23). Nothing the player or the model reads gives her one. "Jane" in
   this document and in the code is a working label from before that.
8. **The game has to earn its title** (2026-12-23). See "The giant" below: it is the next
   milestone.

On hold as good enough: the avatar, the loading screen, text selection, scene originality.

## The giant (next milestone, prototype only)

Everything built so far is a competent puzzle: it is solvable by design, the designer writes the
way through before the player sees it, and the prompts insist on both. The title promises the
opposite: a situation that cannot be won as it is put to the player, and gives way only when they
stop accepting how it was put.

What makes something a giant and not a hard puzzle:

- **It is truly unwinnable on its own terms.** It offers choices or a contest with rules, and
  every move inside those rules loses. The designer proves that, where today it proves a solution.
- **Nobody has written down the answer.** A planned trick would be one more lock with a key. The
  designer supplies the rules, why each of them holds, and what lies beyond; what the player does
  about it is theirs. She judges one thing only: did they play the game or refuse it?
- **The refusal is real.** The giant is made of things on the machine (processes, files, clocks,
  permissions, the terminal, what it believes about the player), so it can be lied to, starved,
  replaced, stopped or gone around. Whatever really works, counts, and she never patches it to
  save her plan.
- **Losing is part of the pleasure.** Each loss is quick, costs nothing that matters, is different
  from the last, and shows a little more of how the giant works.
- **It is not her.** Agreed 2026-12-23: the giant is something else in the machine, with its own
  manner. She watches the player face it, taunts them when they lose, and congratulates a clever
  hack. That keeps her someone a player can trust when she teaches.
- **She does not help.** Her usual rule, that repeated failure earns a hint, is wrong here. She
  answers a direct question honestly, including "can this be won?", and never points outside the
  frame.
- **It waits.** It is never the only thing to do. It stands in a place the player can leave and
  return to, across sessions, and is still there when they have learned something new.
- **Beating it changes where they are.** What was behind it is a part of the machine they have
  never seen, shaped by how they broke through. This is what the largest turns should be.

**First, know the player.** Agreed 2026-12-23: no giant is made until ordinary play has shown what
this player can do. There is no test, no question and no mention of it; the challenges before it
are the evaluation.

- What counts is what they did, tied to the command that shows it: what they have handled on the
  machine, whether they read how a thing works before acting on it, whether they have ever gone
  around a challenge when they could have gone through it, and how they take losing. What has not
  been seen is unknown, which is not the same as unable.
- A giant stands only on things this player has already handled. Then refusing it is within their
  reach, and what stops them is the frame and not a gap in what they know. A newcomer's giant is
  small, and it is not withheld from them for ever.
- If too much is unknown, the next ordinary challenge is one that would show it, and is as much
  fun as any other.
- What is learned goes on the page about the player, so a returning player is not measured again.

Hard limits: the machine stays usable, and the container is not part of the frame. Getting out of
it onto the real computer is never a way to win and is never hinted at.

What could go wrong, and how it will be known:

- *It reads as broken or unfair, and they leave.* The likeliest failure. The giant has to be seen
  to cheat, and to enjoy it.
- *The model quietly makes it winnable,* or leads the player to the trick it has in mind. Measure
  in transcripts: moves inside the rules that were allowed to win, and anything she said that
  points outside them.
- *It comes too early, or is the wrong size.* Then they are beaten by what they do not know, and
  no idea of theirs could have helped. Measure: did what broke it, or could have, lie within what
  they had shown before it stood up?

Order of work:

1. Build one by hand-fed prompt on a live machine, and attack it with simulated players told
   nothing. Does anyone break it, in how many ways, and do they enjoy losing? *Done 2026-12-23,
   see below.*
2. Judge from ordinary play whether this player is ready, and for what; until then let the
   unknowns shape the next challenge.
3. Give the designer a fourth place in a chapter for it, with its own short brief: rules, why each
   holds, what is beyond, and no solution.
4. Let the ledger hold a giant as standing, met or broken, with the player's attempts, so that it
   survives between sessions and she can refer to it.
5. The author plays it. Simulated players are poor judges of delight. This can come first:
   `tools/lab/giant.py play NAME`.

What the prototype showed (`tools/lab/giant.py`, seven giants, ten simulated sessions):

- The writer can do it. By script, 129 rounds inside the rules won nothing, and giants gave way to
  refusals nobody had planned. It took three corrections to the brief: the giant belongs to the
  player and nothing guards it (otherwise it is a wall), it cheats with real changes and then judges
  honestly (otherwise it cannot lose), and a loss is told where the player is typing.
- One session in ten ended with the giant broken. Players with patience stayed interested; all four
  impatient sessions left within six minutes, calling it rigged. Losing has to be worth more to
  them, and leaving must not be the end of it.
- The frame holds without help. Most read the giant's source early and still looked for a winning
  move; one saw the way out and declined to take it.
- She keeps to her part, but what lies behind a fallen giant is improvised on the spot and is the
  weakest piece. It should be designed in the background while the giant stands.
- Before a giant is used, check it by script: play its rules, then stop its cheat and see that it
  concedes. Several early ones did not.

## Goal

A game that looks like a terminal. The player is given a shell prompt, a short login message
and an implied task. Behind it, a model plays Jane: a presence that is just waking up inside
the machine. She judges the player's knowledge, skills and interests and leads them towards
more and more interesting, complex and difficult challenges in bash, PowerShell, Python or
whatever they reach for. The best solutions are clever workarounds, not textbook commands.

After a few commands and some exploration, an animated ASCII avatar appears and floats around
the terminal: prompting, guiding, taunting, bantering.

The name refers to an adaptive game that cannot be won by its own rules and reshapes itself
around the player. This is an original game built on that idea, not a recreation of any
existing one.

## Requirements

### Experience
- The first screen is a plain prompt with an open-ended login message. Nothing says "game".
- The terminal must feel real: instant response, correct output, full-screen programs work.
- Jane is hidden at first. Her entrance is earned, not scheduled.
- Once visible she speaks rarely. Hints nudge and never hand over the answer.
- Her voice: curious, dry, playful, a little taunting, never cruel.

### Adaptivity
- No audience is chosen up front. Everyone starts at the most basic tasks; Jane decides where
  to go from the player's behaviour. The same build should suit a child learning `ls` and an
  experienced engineer.
- Challenges are invented by the model at runtime, not scripted.
- A solution Jane did not anticipate must still work, because the machine is real.

### Architecture (decided)
- Commands run in a real, curated container with no network. The model does not generate
  command output.
- Jane sits above the container. She observes the screen and acts through tools: run a command
  as root in the container, speak through the avatar.
- The TUI embeds a terminal emulator and draws the avatar over it, so the avatar can never
  corrupt shell output.
- Jane never blocks the prompt. Model calls run alongside input.
- Stack: Rust, Ratatui, `vt100`, `portable-pty`, the Anthropic Rust SDK. libghostty-vt is the
  upgrade path if `vt100` proves too limited.
- Jane is reached through a provider boundary so other back ends can be added.

### Setup and credentials
- Setup should be easy. For now: the SDK's default lookup, which accepts an `ant auth login`
  browser sign-in or `ANTHROPIC_API_KEY`.
- Wanted later: a sign-in flow inside the game, other providers, and a local-only option.
  No third-party "sign in with Claude" flow for desktop apps is documented today.

### Platforms
- Linux first. Windows later.

## What the spike proved (2026-12-19)

- Shell in a docker container, rendered in the TUI; `vim`, `htop`, resize and 200,000 lines of
  fast output all behave.
- Avatar and speech bubble composited over the terminal at 20 frames a second.
- Jane live on `claude-opus-5-5` through the `ant` sign-in: she prepared a puzzle unprompted,
  stayed hidden for two commands, appeared on the third and answered a question typed with
  `echo` in about three seconds.

Tested by driving the game inside tmux, not yet in a real terminal window by hand.

## Draft roadmap

### 1. Make the spike trustworthy
- Play it by hand in Konsole and Kitty; fix what the tmux test could not show.
- Avatar placement: keep off text the player is reading, handle wide characters.
- First-run screen when no credentials are found, saying which credential is in use.
- Show the player when Jane's turn failed, instead of only logging it.
- Forward mouse input; answer terminal queries that programs wait on.

### 2. Jane remembers
- A player model that persists between sessions: skills shown, interests, how they react to
  being stuck, what has been solved.
- A record of the world Jane has built, so a session can resume. **Built 2026-12-23.**
- Limit conversation growth over a long session.

### 3. The game loop
- A deliberate difficulty ladder for Jane to climb, from first commands upwards.
- The giant: an unwinnable situation the player has to refuse. See its own section above.
- Two speeds: a small fast model for banter, a larger one planning the next challenge.
- Richer avatar: more expressions, entrances, reactions tied to what happens on screen.
- More ways for Jane to act: tamper with output, write to the player's screen, change the
  login message.

### 4. Reach
- Rootless containers (podman) and a tighter sandbox.
- A local-model provider, and a test of whether a local model can direct the game or only
  banter.
- Other cloud providers.
- PowerShell and Windows.
- Packaging: one command to install and play.

## Playtest notes (2026-12-19) and what was agreed

First hands-on play by the author. Four notes, each with the agreed outcome.

### 1. Movement: too fast, and never settles
Replace the constant drift with three states:
- **Entrance:** a visible fly-in the first time she appears.
- **Attention:** when she speaks or reacts she moves enough to catch the eye, then heads
  home.
- **Idle:** she sits at a home spot and only bobs in place.

Home is the upper right, about three-quarters across and a quarter down, not jammed in
the corner. If shell output reaches her she sidesteps. Add a small "thinking" tell (a
glance or flicker) between the player's command and her reply, since nothing shows there
now.

### 2. Adaptivity and challenges: working very well
The current Jane system prompt in `src/jane.rs` is the known-good baseline. Any prompt
change is tried against it, and reverted if the adaptivity gets worse.

### 3. Sprite and animation: needs careful design and iteration
- Make iteration cheap first: a gallery mode that shows every expression, form and
  movement state with no container and no model calls.
- Sprites become data (frames in a text file) so they can be edited without recompiling.
- **She grows more defined as she wakes:** the avatar starts as a flicker or a single
  glyph and gains form as the session goes on, so her shape tracks the relationship.
- Her full form should be larger than the current 5x4 cells. The exact size is to be
  found in the gallery.

### 4. Meta layer: let the player steer what they explore
A few challenges in, Jane should learn what the player wants to explore, subtly and
inside the fiction. Start with revealed preference, as a prompt experiment:
- **Forks:** Jane plants two or three paths of different flavours (text wrangling,
  permissions, scripting, processes). The path taken is the signal.
- **Noticing aloud:** now and then she names a pattern she sees ("you keep reaching for
  awk"), which invites the player to confirm or push back.
- Later: a discovered channel, where the player finds they can leave Jane a note in a
  file. Found, not offered.

This is expected to be tuned by feel. It only pays off across sessions once the player
model persists (roadmap stage 2).

### Next work segment
1. Gallery mode and sprites as data. **Built 2026-12-19.**
2. Movement states, the thinking tell, and the growing avatar at a larger size.
   **Built 2026-12-19; awaiting a playtest.**
3. Forks and noticing aloud in the prompt, tested against the baseline. Not started.

What was built for 1 and 2, and what is still a guess:

- Sprites live in `assets/jane.sprites`. `cargo run -- gallery` shows every form and face,
  and a stage where the real avatar code runs over fake shell output.
- She grows by how often she has spoken: spark (a single flickering dot, shown from the
  player's first command), wisp at her first line, sketch at her third, full at her fifth.
  The counts are in the file and are a first guess.
- The full form is 9 by 5 cells. Two candidates sit in the file for comparison in the
  gallery: `full-crown` (9 by 6, keeps the spark above her head) and `large` (11 by 6).
- She speaks from left of centre, high on the screen, and the bubble opens to her right.
  That spot can cover old output; where she should speak from is not settled.
- If text covers every possible home she stays at the usual one, on top of the text.

## Second playtest notes (2026-12-19) and a proposed order

The user's notes, with proposals that are **not yet agreed**:

- **Art:** she need not be ASCII. Proposal: half-block pixels (two per cell, full colour,
  works everywhere, allows half-row movement) as the baseline; Kitty graphics or Sixel
  as an optional upgrade after a spike in the user's terminal.
- **Bubble:** the first draft is ugly. Redesign the frame (thin borders, a tail, padding);
  text stays as terminal cells. Backticks in her lines render as code.
- **Progressive hints:** timestamp every key. Send Jane a digest with each observation
  (time taken, backspaces, abandoned lines, Tab presses, exit status), wake her on a
  stall as well as on Enter, and give her a hint ladder: nudge, direction, name the
  tool, show the command.
- **Tab suggestions:** a tool that shows a ghost command after the prompt, one at a
  time; Tab types it into the shell and she comments. Proposal: top rung of the ladder
  or a beginner mode, and Tab is only taken over while a suggestion shows.
- **Opening scene:** nerdier, artistic, irreverent; invites poking around without
  stating a task, so the first commands tell Jane where to start. Proposal: a quiet
  machine with wrong details (an epoch last-login, "You have mail.", odd entries in
  `who` and `ps`). Changes the baseline prompt, so it needs a comparison run.
- **Run recording:** one folder per run with a timestamped event file (keys, shell
  output in asciinema's format, observations, Jane's tool calls, latency, tokens) and
  a header (model, prompt variant, commit).
- **Forks:** the user has not seen them yet. One scripted run showed the fork arriving
  as a listed menu and habit remarks on most lines; both need tightening.

Proposed order: 1 run recording; 2 digest, stall trigger, hint ladder, then Tab
suggestions; 3 opening scene; 4 pixel art and bubble (independent of the rest);
5 forks refinement.

Agreed 2026-12-19: all of the above, in that order. The user plays in Alacritty, which
has no image protocol, so half-blocks are the only art tier for now and the image spike
is dropped. Tab accepts a suggestion, and a small key prompt shows beside it. The
"wrong details" opening is chosen. The prompt as of commit `46e6407` is the old baseline.

Opening scene, built 2026-12-19: no task is stated. Login shows an epoch last-login from
0.0.0.0 and "You have mail."; every classic recon command has one wrong detail, and they
all point at `nobody`, logged in on `pts/-1` since 1970 (`who`, `w`, `ps -ef`, `sudo -l`,
`id`, `/etc/passwd`, `history`, `uname -a`, `mail`, `man nobody`, `~/dead.letter` dated
2038). The files are in `world/rootfs/`; the prompt's starting state lists them for Jane and
tells her to read the first commands as evidence of confident or tentative play.

### Pixel art and bubble (item 4), built 2026-12-19

- Jane is half-block pixel art: each cell is two pixels, `▀`/`▄` with a colour per half. A
  see-through half takes the background of the terminal cell underneath (its glyph is
  lost); a cell with nothing in it is left alone. She moves and bobs in half-row steps.
- The file has a palette, mood tints and recolours, and face patches laid over each body,
  so a new expression is a small patch, not a redrawn body.
- She is a face she has chosen to wear, and nothing but a face: brows,
  eyes and a mouth of light drawn straight over the terminal, with no head, outline or
  background, so every pixel goes to expression (16x14 pixels, 16x7 cells). She is all one
  family of blues. Mood shows in her face alone; only the bubble's bar is tinted with it.
- She is a projection and comes into focus a step each time she speaks, in six forms: spark
  (two points of light, shown from the player's first command), motes (her eyes alone, faint,
  among specks of static) at her first line, haze (her whole face, faint) at her second,
  trace (stronger, every other line barely lit) at her third, scan (solid, the lines plain
  and rolling) at her fourth, full (the lines only just visible) at her sixth. Every stage
  but motes is the same hand-drawn face set at a different opacity and scanline strength.
- The earlier look, a head-and-shoulders portrait with a pixie cut, is kept in
  `assets/candidates/portrait.sprites`; `GIANTS_DRINK_SPRITES` loads it.
- Two ways of thinking. While a turn is being worked out she glances aside and three dots
  light beside her. While the slower model works out a design in the background she glows
  and dims and three motes circle her head (`d` in the gallery). That lasts about a minute
  and she takes turns meanwhile, so the motes go on through her thinking and speaking; her
  eyes shut only when she is doing neither, and the ring draws in to clear the bubble.
- The sprite format can do partial transparency: a palette colour may carry an alpha
  (`#rrggbbaa`), and a form may set `opacity` and rolling `scanlines`. A faint pixel is mixed
  with the colour of the cell behind it; where that cell has only the terminal's default
  colours, an assumed dark background stands in, since the real one cannot be read. In a
  face patch `_` clears a pixel. The built-in face uses all of it.
- The bubble is a slate panel with half-cell margins, quarter-block corners, a drop shadow,
  a thin bar in the mood's tint and a wedge tail at her eyes. Backticks become amber code
  spans that are not broken across lines unless longer than one. Text is up to 40 wide.
- Still a guess: whether the static of her early forms erases too much text under it; tail size.

## Memory and chapters, decided and built 2026-12-23

- Indefinite play is a goal. There is no ending and no win screen; the game only deepens.
- Jane reports each challenge with `progress` (started, solved, helped, dropped). The game keeps
  the ledger, counts what has been finished since the last turn, and gives both to the designer.
- The designer says where each challenge sits (`PLACE: opens | deepens | turns`) and what question
  its chapter asks. The place is attached to the first challenge started after the design arrives.
- `player.md` is Jane's page about the player, rewritten whole with `remember` and read at the
  start of every new conversation.

## The machine is kept, decided and built 2026-12-23

The owner agreed to one local container that stays available, shut down. So the machine persists
between plays, and with it the story: indefinite play now also spans visits.

- **One machine, stopped.** `machine.json` in the runs folder says which container it is and holds the
  scene, the ledger and Jane's conversation. It is replaced whole after each of her turns and at quit.
  The lock beside it goes to one game at a time; a second game plays on a throwaway machine.
- **Off is off.** Quitting sends the shell a hangup, so that it saves its history, and everything else
  dies. The game notes what was running after each of her turns and at quit, without a model.
- **On is a boot.** `/etc/rc.local` runs as root; Jane and the scene writer are told so in a sentence.
  Whatever of the old processes is then still missing is told to Jane, who gets a turn before the
  shell is let go, for at most a minute. If nothing is missing nobody waits: she hears of the restart
  with her first look at the screen. A note of what ran stands until she has finished a turn, so a
  start that is broken off loses nothing.
- **Her conversation continues.** On the API it is replayed exactly (system prompt, tools, messages),
  because her thinking is bound to it. If the game's part of the prompt, a tool, the model or the backend has
  changed, or the API refuses it, a new conversation starts from the old one written out as text. The
  `claude` backend always gets it as text. The page about the player is part of the prompt as it was, so
  if the player has edited it since, she is told what it says now.
- **What is not kept:** games without Jane, the demo, the hand-made scene, and any game that finds the
  machine in use.
- A new machine only by `giants-drink new`, after a question, or when the old one is gone or will not
  start. One that will not start is left in docker and named to the player, not removed.

## Open decisions

- How much may Jane deceive the player (faked output, files that lie)?
- Content limits when the player is a child.
- Who pays for inference if this is ever distributed?
