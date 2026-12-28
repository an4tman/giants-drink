# How we work

The process that carries development on between the owner's visits. It lives in the repository because an
agent knows only what it can read. Role definitions are in `.claude/agents/`.

## Who does what

| Role | Does | Does not |
|---|---|---|
| **Owner** | Sets the goals; looks in, plays, gives feedback | Get waited for |
| **Orchestrator** (the main session) | Picks the task, writes its brief, hands it out, checks the evidence, merges, keeps these documents true | Build more than a few lines, or grade its own work |
| **Builder** | Builds one task in its own worktree, with code tests | Say whether players will like it, or merge it |
| **Reviewer** | Reads the change against the brief; looks for bugs and unmet criteria | Fix them, or read the builder's report |
| **Playtester** | Runs simulated players and blind judges on builds called A and B, and reports | See the brief, the change, or which build is new |

**Who sees what is the point.** A tester who has read the brief finds what the brief promised. The
simulated players see only the screen; the judges see only recordings.

## One task

1. **Pick** the next task of the current stage in [ROADMAP.md](ROADMAP.md).
2. **Brief.** Copy [tasks/TEMPLATE.md](tasks/TEMPLATE.md) to `tasks/NNN-name.md`. The criteria are written before
   anything is built, each one checkable and tied to a requirement in [GOALS.md](GOALS.md).
3. **Build.** A builder, in a worktree, commits as it goes, code tests green.
4. **Review.** A reviewer gets the brief and the change. Real problems go back to the builder.
5. **Play**, if the change can be felt by a player. The playtester gets two builds, before and after, under
   neutral names. A change to tools or documents skips this and says so.
6. **Decide.** The orchestrator opens the evidence itself: at least one recording or raw output for every claim that
   the decision rests on. Running the builder's own tool again shows only that it repeats itself; for a number that
   matters, look at the raw data it was made from. Then it merges, sends back, or drops the task.
7. **Record** the result in the task file, failures included, and update the state column in GOALS.md.

**Two tries.** If a task misses its criteria twice, stop, go back to the last good version and rethink the
brief. Fixes are not stacked on something broken.

## How much evidence

| Question | Sessions |
|---|---|
| Does it still work? | 3 short ones, different personas |
| Is it better than before? | 10 or more on each side, the same personas on both |
| Is the stage done? | Its "done when"; and where players can feel the change, every persona, one hour-long session, one series of 5 visits, a fun run against the stage before |

Five sessions a side could not tell our two prompts apart. When a difference is within the noise, the
report says "no difference found", and the simpler version stays.

Testing runs on the owner's Claude plan (`GIANTS_DRINK_BACKEND=claude`), never on paid Anthropic credit. Other
companies' models are paid from the owner's OpenRouter key, within its limit. The plan has a
usage limit, so sessions run a few at a time and the cheapest check that could fail goes first.

## The owner looks in

Development does not wait for the owner. Judgements, fun included, are made on evidence by the roles above. When a
question comes up that the owner might see differently, the orchestrator picks the answer that fits the goals
best, writes it in [DECISIONS.md](DECISIONS.md) as its own (the owner can overturn it), and goes on.

[STATUS.md](STATUS.md) is what the owner reads on looking in: what is new and how to try it in one command, what is under
way, what was decided, what went wrong. It is updated with every finished task. Whatever the owner says
comes first in the next piece of work.

**When a stage's "done when" is met**, the stage goes to `main`, is pushed, and the next begins.

**Only these wait for a yes:**
- changing a goal, or a promise made to players;
- spending beyond a limit the owner has set (OpenRouter: the key's own limit; paid Anthropic credit: none);
- deleting something of the owner's;
- licence, title, accounts, and speaking in public (releases, posts, package registries).

One of these does not stop the rest: the question goes into STATUS.md and other work goes on.

## Writing prompts for the game

- Say what to do and who she is. Keep to positive terms: see "How her character is tuned" in GOALS.md.
- Short, with no examples that could come back as output.
- One change at a time, compared in play with the version before it.

## House rules

- One branch per stage, named after it. Builders branch from it, and their commits come back by merge. The next
  stage may begin on its own tasks while the last task of this one is finishing.
- Recordings that a result rests on are copied from the builder's worktree to `tools/lab/out/` in the main checkout before that
  worktree is removed. A worktree goes when its branch is merged and its recordings are safe.
- Commit at each milestone with green tests; `cargo test` and a release build before any merge.
- Stage files by name. In `.claude/`, only `agents/` belongs in the repository.
- Clean up the containers, tmux servers and worktrees you made, and no others.
- This repository is public. No recordings of real people, personal details, secrets, or business and legal
  notes; those stay with the owner.
- Never tell the owner how a giant is beaten. They play them too.

## Picking up where it was left

Read GOALS, ROADMAP and this file; then the newest files in `tasks/`; then `git log` and `git worktree list`. A
task whose state is not `done` or `dropped` is what to go on with.

While a task is being built, its branch is ahead of the stage branch, its task file included. [STATUS.md](STATUS.md) names
the branch of every open task; read it with `git log STAGE..BRANCH` and `git show BRANCH:docs/tasks/...`. A builder belongs to the session that
started it: in a new session it is gone, and its branch is all that is left. Check that the last commit is hours
old and that no process of its worktree is running, then give a new builder the brief and that branch.
