# How we work

The process that carries development on between the owner's visits. It lives in the repository because an
agent knows only what it can read. Role definitions are in `.claude/agents/`.

## Who does what

| Role | Does | Does not |
|---|---|---|
| **Owner** | Sets goals, approves stages, judges fun | |
| **Orchestrator** (the main session) | Picks the task, writes its brief, hands it out, checks the evidence, merges, keeps these documents true | Build more than a few lines, or grade its own work |
| **Builder** | Builds one task in its own worktree, with code tests | Say whether players will like it |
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
   the decision rests on. Then it merges, sends back, or drops the task.
7. **Record** the result in the task file, failures included, and update the state column in GOALS.md.

**Two tries.** If a task misses its criteria twice, stop, go back to the last good version and rethink the
brief. Fixes are not stacked on something broken.

## How much evidence

| Question | Sessions |
|---|---|
| Does it still work? | 3 short ones, different personas |
| Is it better than before? | 10 or more on each side, the same personas on both |
| Is the stage done? | Every persona, one hour-long session, one series of 5 visits, then the owner |

Five sessions a side could not tell our two prompts apart. When a difference is within the noise, the
report says "no difference found", and the simpler version stays.

Testing runs on the owner's Claude plan (`GIANTS_DRINK_BACKEND=claude`), never on paid API credit. It draws on a
usage limit, so sessions run a few at a time and the cheapest check that could fail goes first.

## When to stop for the owner

Otherwise the orchestrator goes on by itself to the end of the stage.

- A goal, a decision or a promise would change.
- It would spend API credit or other money.
- It would be public: a push, a release, a post.
- Something of the owner's would be deleted.
- Two honest readings of a goal lead to different games.
- Only a person can answer it: is it fun?

**At the end of a stage** the owner gets a short report: what is new and how to try it in one command, what the
evidence says, what failed, what needs deciding. After approval the stage branch goes to `main` and is
pushed. Until then it stays on this computer.

## Writing prompts for the game

- Say what to do and who she is. Keep to positive terms: see "How her character is tuned" in GOALS.md.
- Short, with no examples that could come back as output.
- One change at a time, compared in play with the version before it.

## House rules

- One branch per stage, named after it. Builders branch from it, and their commits come back by merge.
- Commit at each milestone with green tests; `cargo test` and a release build before any merge.
- Stage files by name. In `.claude/`, only `agents/` belongs in the repository.
- Clean up the containers, tmux servers and worktrees you made, and no others.
- This repository is public. No recordings of real people, personal details, secrets, or business and legal
  notes; those stay with the owner.
- Never tell the owner how a giant is beaten. They play them too.

## Picking up where it was left

Read GOALS, ROADMAP and this file; then the newest files in `tasks/`; then `git log` and `git worktree list`. A
task whose state is not `done` or `dropped` is what to go on with.
