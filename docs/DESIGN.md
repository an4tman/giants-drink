# Giant's Drink: goal, requirements and draft roadmap

Status: draft, written 2026-12-19 after the first spike. The goal and requirements come from
the design conversation. The roadmap order is a proposal and has not been agreed.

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
- A record of the world Jane has built, so a session can resume.
- Limit conversation growth over a long session.

### 3. The game loop
- A deliberate difficulty ladder for Jane to climb, from first commands upwards.
- Challenges that reward breaking the frame, and Jane recognising when the player has.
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

## Open decisions

- Does a session end, or is the machine persistent between plays?
- Is there a win condition, or does the game only deepen?
- How much may Jane deceive the player (faked output, files that lie)?
- Content limits when the player is a child.
- Who pays for inference if this is ever distributed?
