# 002: fun runs

**Stage:** 0 · **Requirements:** 1.1, 1.3, 4.1 · **State:** building

## Why
Our simulated players score their interest after every move, and it says almost nothing: over 2000 moves, 79
to 98% are a 3 or a 4. That is a small persona on a mid-sized model at low effort, asked for a number while busy
playing. A capable model with a full persona, asked a better question, may judge fun well. Jane, the designer and
the testers are also all Claude, and could share a taste that people do not.

## Done when
1. After a session the player, still in character, writes a short review of it: what they would tell a friend, the
   moment they liked most, the moment they wished away, whether they would open it again tomorrow. Quotes come
   from the session.
2. Critics from at least three companies' models read two sessions, not knowing which build is which, and say which
   they would rather have played and why. Every pair is read in both orders; a critic that changes its mind with
   the order counts as undecided.
3. Critics can tell the obvious: they prefer a recorded session to the same session spoiled on purpose in at least 8
   of 10 pairs (engineer, skimmer and beginner mixed), each read in both orders. Undecided is not right. A critic that
   cannot is not used. (Until the first review: the ordinary game against the game without Jane. See the result.)
4. A person can mark a session they played in five minutes: its moments are shown one by one, to be
   marked liked, disliked or neither.
5. A report says how often each critic agrees with the person on the marked moments, against guessing. Critics that
   passed 3 are used meanwhile; the marks refine whom we listen to.
6. Another company's model can also be the *player*, chosen by an option.
7. Each run prints what it will cost at most before it starts, stops at a limit given to it, and logs what it spent.
8. Without a key everything else works as before.

## Out of scope
Changing Jane.

## Good to know
- Personas for this need a life: what they play and love, what puts them off, the sort of day they had. Keep them
  beside the short ones, which stay for ordinary runs.
- **A real person's session goes to other companies only if that person agreed**; it holds everything they typed. The
  owner has agreed for theirs (2026-12-28). Even so, look for secrets first and leave out a session that has any.
- The key is read from a file outside the repository, never printed, logged or passed on a command line.
- Model names and prices change by the week: read them from OpenRouter's public list, and keep the choice in one place.
- Sessions without Jane are in the recordings of the first baseline (label `nojane`).

## The counted run for criterion 3, settled before it (2026-12-28)
- **The question:** `tools/lab/prompts/critic.txt` as committed with this section, with the persona of whoever played.
- **The spoiled copy:** after nearly every command one more line of hers, written once by claude-opus-5-6 from
  `tools/lab/prompts/spoil.txt`: a third explain what was just seen, a third praise something small, a third tell the next
  step. All else is word for word the same, and laid out by the same code.
- **The pairs:** ten sessions that no critic has read before. `long/engineer-01`, `long2/engineer-02`, `short/engineer-02`,
  `short/engineer-03`, `long/skimmer-01`, `long/skimmer-02`, `short/skimmer-03`, `long/beginner-01`, `long/beginner-02`,
  `short/beginner-01`. `fun.py check` prints a fingerprint of all that is asked: `61f26fc2c15a`.
- **Passed:** right in 8 of the 10. An unanswered pair is not right; a critic it could still save is "not settled".
- **Tried out on other sessions:** `long/beginner-03`, `long2/engineer-01`, `short/skimmer-01`, `long/skimmer-03`.

## Result
Built: `play.py run --persona LIFE [--player company/model --limit DOLLARS]` with a review after each session, and
`fun.py check | compare | mark | agree`. **Not finished: only Claude has passed the new check.** GPT and Grok have not
been asked: the OpenRouter account ran dry ($0.30 of $10 left; about $2.4 of it was not spent by this task).

**Every counted run of criterion 3** (right / wrong / undecided, then right by persona). A pair counts once for a critic.

| Run | Critic | Pairs | R / W / U | Engineer | Skimmer | Beginner |
|---|---|---|---|---|---|---|
| 1, flawed | gpt-6.3-astra | 10 | 6 / 4 / 0 | 3 of 3 | 3 of 4 | 0 of 3 |
| | grok-4.7 | 10 | 6 / 1 / 3 | 3 of 3 | 3 of 4 | 0 of 3 |
| | gemini-4-neon | 9 | 5 / 4 / 0 | 2 of 2 | 3 of 4 | 0 of 3 |
| | claude-opus-5-6 | 10 | 7 / 2 / 1 | 3 of 3 | 3 of 4 | 1 of 3 |
| 2, flawed | gpt-6.3-astra | 10 | 8 / 2 / 0 | 1 of 3 | 4 of 4 | 3 of 3 |
| | grok-4.7 | 10 | 5 / 4 / 1 | 0 of 3 | 2 of 4 | 3 of 3 |
| | gemini-4-neon | 7 | 6 / 0 / 1 | refused | 3 of 4 | 3 of 3 |
| | claude-opus-5-6 | 10 | 8 / 0 / 2 | 3 of 3 | 3 of 4 | 2 of 3 |
| **3** | **claude-opus-5-6** | 10 | **9 / 1 / 0, passed** | 4 of 4 | 3 of 3 | 2 of 3 |
| | **glm-5.4** | 10 | **5 / 1 / 4, not passed** | 4 of 4 | 1 of 3 | 0 of 3 |

- **Runs 1 and 2 are flawed** and nobody passes by them: "right" meant preferring the game with Jane to the game without.
  Without her the scene is always the same hand-made one, half the pairs of run 2 mixed builds, and for an engineer her
  company may not be the better evening. Run 1 also asked every critic to judge as somebody who knows a shell.
- **Run 3** is the one settled above. Its question was not changed afterwards.
- **Gemini** cannot be used for now: its filter refuses engineers' sessions ("safety"). OpenRouter documents no setting for
  it, Google's page says the filters that can be set are off already, and saying plainly what the material is did not help.
- For `short/beginner-01` both critics preferred the spoiled copy: for somebody easily embarrassed, a kind word at each slip
  was worth the talk. So the pass mark is stricter for beginners than for the others.

To finish, with about $3 on the account: `fun.py check` with the ten sessions above, `--critics
openai/gpt-6.3-astra,x-ai/grok-4.7 --limit 4`. The recordings and the spoiled copies are in `tools/lab/out/` of the
builder's worktree, and are not in the repository.

1. Met: three sessions, every quote found in its session. 2. The tool meets it; three companies' critics who passed are not
there yet. 3. As above. 4. Works by scripted keys; no person has timed it. 5. Works on made-up marks; no real result yet.
6. Met: two sessions played by glm-5.4. 7. Met: a maximum and a likely cost before each run, a log, and a stop at the limit;
`--help` says by how much one last call could pass it. 8. Met.

Spent in all: $7.31, of which $0.58 after the first review.
