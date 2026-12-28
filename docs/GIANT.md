# The giant

The design of what the title promises (goal 6). Prototype only so far; stage 1 of the [roadmap](ROADMAP.md) builds it into the game.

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
5. Fun runs judge whether losing to it is a pleasure. The owner can play one at any time
   (`tools/lab/giant.py play NAME`), and what they say outweighs the rest.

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
