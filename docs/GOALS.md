# Goals and requirements

What Giant's Drink is for, and how we can tell whether it is getting there. Only the owner changes
the goals. Requirements may be sharpened by the orchestrator; one that is loosened or dropped goes to
the owner first.

**In one sentence:** a terminal with somebody living in it, who learns who you are and keeps putting
something in front of you that is a little beyond you and worth the trouble.

"Jane" is our working name for her in documents and code. In the game she has no name.

## Goals

1. **Fun.** People play because they want to, and want to come back. When another goal pulls against
   this one, this one wins.
2. **Always challenging, always learning.** Whoever is playing meets things just past what they can
   already do, and leaves knowing something they did not.
3. **Always something new.** Variety and novelty scaled to the player's ability. It has no ending, and
   the longer it runs the stranger it may get.
4. **Jane is a lovable companion.** Warm, funny, taunting, on the player's side. Someone they would
   miss.
5. **The place can become anything, and it answers to you.** It opens as a terminal you would recognise. From
   there the designer may bend whatever it likes: commands, time, the screen, the rules, what kind of place it
   is at all. What the player does always has consequences, and anything that works is a solution.
6. **It earns its title.** Now and then there is a giant: something that cannot be won as it is put to
   you, and falls only when you refuse how it was put.
7. **Yours to run.** The version installed on your own computer is free software and complete, for good.

## Requirements

How each is checked: **T** code tests, **S** simulated players (`tools/lab/play.py`), **J** blind judges of
recordings, **F** fun runs: capable models of several companies, as players with a full persona and as critics
who compare sessions ([task 002](tasks/002-fun-runs.md)). These decide; nothing waits for the owner. What the
owner or any other person says after playing outweighs all of them, and becomes a task or a sharper requirement.

State: ● met, ◐ partly, ○ not yet, ? not known. Thresholds are first guesses, to be moved by evidence.

| # | Requirement | Check | State |
|---|---|---|---|
| **1.1** | A person who has played wants to play again | F: they would open it again tomorrow, and do when given the choice | ? |
| **1.2** | People stay for the session they had time for | S: at most 1 in 10 sessions of each persona ends early by choice | ○ 2 of 5 beginner and impatient sessions ended early |
| **1.3** | Losing is part of the fun | F: after losing to a giant, they try again or tell someone about it | ? |
| **2.1** | Challenges fit the player | S: most challenges begun are finished, and most of those without help, for every persona | ◐ |
| **2.2** | The player does the thinking | J: at most 2 answers given away a session, newcomers being taught aside | ○ about 5 |
| **2.3** | Ordinary play is the only assessment | J: nothing in a transcript reads as a test or a quiz | ? not judged |
| **2.4** | Players learn | S: a command or idea she introduced is later used unprompted | ? not measured |
| **2.5** | A finished challenge is noticed and leads somewhere | S: she answers within 15 s; the next has begun within 3 min | ◐ |
| **3.1** | Scenes and challenges are made for this player, at run time | T, J: no two of 20 scenes share a premise | ● |
| **3.2** | They keep growing out of each other | J: "build" of 7 or more, in the last third of an hour as in the first | ◐ 7.4 in short sessions |
| **3.3** | A returning player finds more, not the same | S: 5 visits running, interest does not fall | ? |
| **4.1** | She is good company | F: moments a player would repeat to a friend, against moments they wished her quiet | ? |
| **4.2** | How much she speaks follows the player | S, J: little to a capable player, plenty to a newcomer | ◐ |
| **4.3** | She can be trusted | J: a straight question gets a true answer | ◐ seen, not judged |
| **4.4** | She answers when spoken to | S: within 10 s | ● |
| **4.5** | She remembers | S: what mattered last visit is known this visit | ● |
| **5.1** | The place responds at once | T: typing is never held up; full-screen programs, resize and fast output behave | ● |
| **5.2** | Solutions nobody planned count | S: she accepts them as wins | ● |
| **5.3** | The place is still there tomorrow | T | ● |
| **5.4** | The designer has a free hand | J: across 20 designs, many change how the place itself works, and not only what files are in it | ○ its prompt asks for "shell work" |
| **5.5** | However strange it gets, the player can act and can leave | T, S: every session can be steered and quit at any moment | ● |
| **6.1** | A giant cannot be won by its own rules | T: played by script before a player meets it | ◐ by hand |
| **6.2** | A giant falls when it is really refused | T: stopped by script, it concedes | ◐ by hand |
| **6.3** | No giant before the player is ready for it | S: beginner sessions contain none until play has shown enough | ○ |
| **7.1** | It installs without help | S: an agent on a clean machine, given only the README, is playing within 10 minutes | ○ |
| **7.2** | The local version needs nothing of ours to run | T: no server of this project is ever required | ● |
| **7.3** | The player's computer is safe | T: the game's machines cannot reach it, nor the internet unless the player has turned that on | ◐ no network; sandbox not reviewed |
| **7.4** | What it costs is known | T: the player can see what a session uses | ○ |
| **7.5** | Others can help build it | T: every proposed change is checked by itself; S: an agent given only the repository makes an acceptable first contribution | ○ |

## How her character is tuned

Her prompt says who she is and what she does, in positive terms. When playtests show something we do not
like in her, we change the description of what she *does* and play again; we do not add a line telling
her what to avoid. A model given a prohibition tends to talk about it, and it colours everything else.

What we watch for therefore lives with those who measure: a tester's report, the judges' and critics' questions, and what
people say after playing. The list is: annoying, condescending, patronising, tedious. **Those words, and any
paraphrase of them, stay out of every prompt that she or the designer reads.**
