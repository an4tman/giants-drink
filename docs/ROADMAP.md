# Roadmap

Stages in order. Each ends on evidence, with something the owner can try, and the next one begins. Tasks inside a stage are the orchestrator's to split and order; they live in [tasks/](tasks/).

**Now: stage 1**, with one task of stage 0 waiting for credit. The order follows three ideas: fun first; then real players as early as we can, since
they know what simulated ones cannot; then the strange places, each built on the one before.

| Stage | What it brings | Done when |
|---|---|---|
| **0. Foundation** | Goals, roadmap and process written down; testers that type like people; automatic checks (CI) | A fresh session picks up the next task from these documents alone |
| **1. The giant** | Giants in the ordinary game, made for the player who meets them | Players of every kind meet one that fits them; critics count it among the best moments; the impatient come back to it |
| **2. Good company** | Jane tuned by play; beginners and the impatient stay; the designer's first free hand | 1.2, 2.2, 4.1 and 5.4 hold for every persona |
| **3. In people's hands** | One-step install, first-run sign-in, visible cost; open to contributors | An agent on a clean machine installs and plays from the README alone |
| **4. Score** | Points and a local leaderboard | Critics prefer the game with them, and she is no worse company for it |
| **5. Other places** | Other shells and environments; several machines; images and other media | One session moves between two kinds of place and it feels like one game |
| **6. Break in** | Planted vulnerabilities, red-team tools and technique | A giant on a machine you do not own falls to a real attack |
| **7. Off the rails** | The late game: places that are no shell at all, and what becomes of Jane | Late sessions are preferred to early ones, and critics are surprised |
| **8. Together** | Global leaderboard; a version played in the browser, delivered automatically (CD) | Planned with the owner: it involves money, accounts and other people's data |

## The stages

**0. Foundation.** These documents. Simulated players with believable hands, checked against real play, and
fun runs whose critics can tell a good session from a poor one. One task taken through the whole process.
Every push and proposed change is built, tested and checked by itself ([task 003](tasks/003-ci.md)).

**1. The giant.** Design in [GIANT.md](GIANT.md). What lies behind a giant is designed while it stands. Every giant
is checked by script before a player meets it. Readiness is read from ordinary play. The ledger remembers
a giant as standing, met or broken, so that walking away is not the end.

**2. Good company.** Her prompt rewritten in positive terms and tuned by play. The impatient player's first
five minutes. The beginner who stops because they think it is over, or because a choice weighs too much.
Return visits judged as whole sessions. The designer's prompt stops
asking for shell work and offers the whole place instead: commands that behave oddly, a prompt that talks back,
time that runs wrong. All of that is possible in today's container. Later stages keep checking what this one gains.

**3. In people's hands.** Prebuilt program and machine image; docker or podman; sign-in on first run; what a
session costs, shown. A review of the sandbox by someone whose job is to get out of it. A local-model
option, if one proves able to run the game. For contributors: a guide, templates for issues and changes, a code of
conduct, a private way to report security problems, first tasks marked as such, and releases built by CI. Playtests need
a model and somebody's plan or key, so contributors run what they can and maintainers run the rest. The terms
under which contributions are accepted are the owner's to choose, before the first one is.

**4. Score.** Points for wit over speed: an unplanned solution, a giant refused, something learned. Open
question: how a score lives in the fiction, since the first screen does not say it is a game. Local only
here. Everyone's challenges differ, and a score kept on your own computer can be edited, so a fair global
board waits for stage 8.

**5. Other places.** First the seam: a "place" becomes a part that can be swapped, with Jane above it, and it
need not be a container or even run commands. Then places: other shells, language prompts, databases, PowerShell, old systems. Then several machines on a
network that exists only inside the game. Pictures and other media where the terminal can show them, with
the half-block art everywhere else (the owner's Alacritty has no image protocol).

**6. Break in.** Builds on the network of stage 5. Machines with real weaknesses in them, the tools to find
and use them, and giants that yield to that. Targets are always machines of the game. Real internet access
is a separate switch, off by default and thrown by the player; no challenge needs it, and Jane never points a
tool at anything outside the game. The way out of the sandbox onto the player's own computer is never a target.

**7. Off the rails.** What the earlier places make possible: places with their own physics, interfaces that
should not exist, a machine that is not one. With it, Jane's evolution. One idea to play with: something
else in the machine reaches her, and the player has to work out who is speaking. It would work because she
has been trustworthy until then, so it has to be designed with goal 4 in hand. The world and its names
are our own.

**8. Together.** Global leaderboard, and the same game in a browser. Every change that passes its checks can be put
in front of players in small steps, watched, and taken back. The local version stays complete.

## Kept in mind from now on

- **The game and its window are separate things.** Whatever decides, remembers and talks to the model
  should not depend on being drawn in a terminal, so that stages 5, 7 and 8 do not need a rewrite.
- **A place is not always a bash shell.** New code that assumes so says it in one spot.
