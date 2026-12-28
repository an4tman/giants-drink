#!/usr/bin/env python3
"""Fun runs: critics of several companies say which of two sessions they would rather have played, and a
person says which moments of a session they liked, to find out which critics are worth listening to.

  fun.py check ORDINARY WITHOUT_JANE --limit DOLLARS
      which critics can tell the obvious. The result goes into critics.json; those that cannot are not used
  fun.py compare A B --limit DOLLARS      which of two builds the critics would rather have played
  fun.py mark SESSION                     a person goes through a session they played, one key a moment
  fun.py agree [SESSION ...] --limit DOLLARS    how often each critic agrees with those marks

A and B are labels of play.py (LABEL[,LABEL]) or run folders. Sessions are paired by persona, cut to the same
length, and every pair is read in both orders; a critic who changes its mind with the order is undecided. SESSION
is LABEL/engineer-01 or a run folder; without one, `agree` takes every marked session under out/play.

The critics are the models in critics.json, or those given with --critics. company/model is asked through
OpenRouter and costs money; a plain name is a model of the claude tool, which does not. Without a key, or without
--limit, only the latter are asked. Nothing is asked twice: answers are kept in out/play/critics/.

A person's own session holds everything they typed. It is read by critics only with --agreed, which says that
this person agreed, and only when no secret is found in it. Its marks are kept beside the recording.
Sessions to play with fuller personas (lives/) or another company's player: play.py run --persona margit --player ...
"""
import argparse, collections, getpass, glob, hashlib, json, os, re, socket, sys, termios, time, tty
from concurrent.futures import ThreadPoolExecutor

import openrouter, play, replay

HERE = os.path.dirname(os.path.abspath(__file__))
CRITICS = f"{HERE}/critics.json"
MARKS = ("liked", "disliked", "neither")
JOBS = 2  # Questions at a time. OpenRouter sets credit aside for each, and refuses (402) when several are more than is left.
PASS, PAIRS = 0.8, 10  # Right in 8 of 10 pairs, and no fewer than 10 of them.

# ---- Whose session, and may it be read ----------------------------------------------------------

SECRETS = {
    "a private key": r"-----BEGIN [A-Z ]*PRIVATE KEY",
    "a key or token": r"\b(?:sk-[\w-]{16,}|gh[pousr]_\w{20,}|github_pat_\w{20,}|glpat-[\w-]{16,}|AKIA[0-9A-Z]{16}|AIza[\w-]{30,}|xox[abprs]-[\w-]{10,}|eyJ[\w-]{10,}\.[\w-]{10,}\.[\w-]{5,})",
    "a password or key being set": r"(?i)(?:passw(?:or)?d|passphrase|secret|token|api[_-]?key)\w*\s*[=:]\s*['\"]?[^\s'\"]{4,}",
    "a login in an address": r"\w+://[^\s/:@]+:[^\s/@]+@",
    "a credential in a header": r"(?i)\b(?:bearer|basic)\s+[\w.~+/=-]{16,}",
    "an e-mail address": r"[\w.+-]+@[\w-]+(?:\.[\w-]+)*\.[a-z]{2,}\b",
}

def secrets(run):
    """What kinds of secret a run holds, never the secret itself. Looks at all that was on the screen and all
    that was typed, also where the screen did not show it; rather one too many than one missed."""
    record = replay.replay(run)
    shown = "\n".join(text for _, _, text in replay.seen(record, lines=10**9, width=10**9)) + "\n" + replay.plain(replay.Cast(run).text)
    typed = ""
    for e in replay.read_events(run):
        if e["type"] == "key": typed += "\n" if e.get("name") == "Enter" else e.get("bytes", "") if len(e.get("bytes", "")) == 1 and e["bytes"] >= " " and e["bytes"] != "\x7f" else ""
        elif e["type"] == "paste": typed += e.get("text", "")
    everything = shown + "\n" + typed
    found = {kind for kind, form in SECRETS.items() if re.search(form, everything)}
    if re.search(r"(?i)(?:password|passphrase)[^\n]{0,40}:\s*$", shown, re.M): found.add("something typed at a password prompt")
    if any(re.search(r"[A-Z]", w) and re.search(r"[a-z]", w) and re.search(r"\d", w) and "/" not in w for w in re.findall(r"\S{20,}", typed)): found.add("a long random word that was typed")
    for kind, name in (("this computer's user name", getpass.getuser()), ("this computer's name", socket.gethostname())):
        if len(name) > 3 and re.search(rf"\b{re.escape(name)}\b", everything, re.I): found.add(kind)
    return sorted(found)

def simulated(folder):
    return os.path.exists(f"{folder}/session.json")

def readable(session, agreed):
    """May critics read this session? Says why not."""
    if session["simulated"]: return True
    if not agreed: print(f"left out: {session['id']}: a person's own session. If they agreed that it is read by models of other companies: --agreed"); return False
    found = secrets(session["folder"])
    if found: print(f"left out: {session['id']}: it may hold {', '.join(found)}")
    return not found

def folder_of(name):
    for folder in (name, f"{play.OUT}/{name}", f"{play.OUT}/{name}/v1"):
        if os.path.exists(f"{folder}/session.json") or os.path.exists(f"{folder}/events.jsonl"): return os.path.abspath(folder)
    sys.exit(f"no such session: {name}")

def load(name):
    folder = folder_of(name)
    return play.load(folder) | {"folder": folder, "simulated": simulated(folder)}

def group(labels, agreed):
    """The sessions of one side, by persona."""
    found = collections.defaultdict(list)
    for label in labels.split(","):
        names = [os.path.dirname(f) for f in sorted(glob.glob(f"{play.OUT}/{label}/*/v*/session.json"))] or [label]
        for name in names:
            s = load(name)
            if s["end"] in ("failed", "interrupted") or not s["play"] or not s["n"]["commands"]: print(f"left out: {s['id']}: {s['end'] or 'nothing played'}")
            elif s["n"]["notices"]: print(f"left out: {s['id']}: she could not be reached for a part of it")
            elif readable(s, agreed): found[s["persona"]].append(s)
    return found

# ---- Asking ------------------------------------------------------------------------------------

def critics(given, passed):
    """The critics to ask: those given, or those of critics.json; `passed` leaves out who has not passed the check."""
    known = json.load(open(CRITICS))
    if given: return given.split(",")
    chosen = [name for name, was in known.items() if not passed or (was and was["passed"])]
    if not chosen: sys.exit("no critic has passed the check yet: fun.py check, or name some with --critics")
    return chosen

def kept(critic, system, text):
    return f"{play.OUT}/critics/answers/{hashlib.sha256(json.dumps([critic, system, text]).encode()).hexdigest()[:24]}.json"

def ready(names, questions, limit):
    """Says what the questions can cost at most, opens the purse, and returns the critics who can be asked."""
    abroad = [n for n in names if "/" in n]
    missing = "no key in " + openrouter.KEY if not openrouter.have_key() else "no --limit given" if limit is None else None
    if abroad and missing:
        print(f"not asked, {missing}: {', '.join(abroad)}")
        names, abroad = [n for n in names if "/" not in n], []
    if not names: sys.exit("nobody to ask")
    total = 0.0
    for name in abroad:
        new = [(system, text) for system, text in questions if not os.path.exists(kept(name, system, text))]
        try: cost = sum(openrouter.most(name, system + text) for system, text in new)
        except (RuntimeError, OSError) as error: sys.exit(str(error))
        print(f"{name}: {len(new)} new questions, at most ${cost:.3f}")
        total += cost
    if abroad:
        print(f"at most ${total:.3f} if all is answered at the first try; stops at the limit of ${limit:.2f}", flush=True)
        openrouter.PURSE = openrouter.Purse(limit)
    return names

def answers(names, questions, good):
    """Every critic's answer to every question, as {(critic, number of the question): answer or None}."""
    stopped = []
    def one(job):
        name, k = job
        system, text = questions[k]
        path = kept(name, system, text)
        if os.path.exists(path): return job, json.load(open(path))
        for attempt in range(2):
            try: said = play.ask_json(system, text, effort="medium", timeout=400, model=name)
            except openrouter.OverLimit as error: stopped.append(str(error)); return job, None
            except RuntimeError as error: print(f"{name}: {error}", flush=True); return job, None
            if good(said):
                os.makedirs(os.path.dirname(path), exist_ok=True)
                with open(path, "w") as file: json.dump(said, file, ensure_ascii=False)
                return job, said
        print(f"{name}: an answer that does not fit the question", flush=True)
        return job, None
    with ThreadPoolExecutor(JOBS) as pool: found = dict(pool.map(one, [(name, k) for name in names for k in range(len(questions))]))
    if openrouter.PURSE:
        if stopped: print(f"STOPPED, {len(stopped)} questions not answered, what follows is incomplete: {stopped[0]}")
        print(openrouter.PURSE.told())
    return found

# ---- Two sessions side by side --------------------------------------------------------------------

def question(name, session):
    """A question to the critics, about the person who played: fun for one is not fun for another."""
    person = play.who(session["persona"])[1] if session["persona"] else "Nothing is known of them but what the recording shows."
    with open(f"{HERE}/prompts/{name}.txt") as file: return file.read().replace("{PERSON}", person)

def pair_text(a, b):
    """Two sessions as a critic reads them: up to the same minute, their output cut to the same number of lines."""
    until = min(s["play"]["last"] - s["play"]["start"] for s in (a, b))
    for lines in (9, 6, 4, 2):
        texts = ["\n".join(line for _, _, line in replay.seen(s["play"], lines=lines, until=until)) for s in (a, b)]
        if max(map(len, texts)) < 20000: break
    return texts

def compare(side_a, side_b, names, limit, pairs, agreed):
    """Returns {critic: Counter of a, b, undecided, unanswered}."""
    a, b = group(side_a, agreed), group(side_b, agreed)
    matched = [(x, y) for persona in sorted(a.keys() & b.keys()) for x, y in zip(a[persona], b[persona])][:pairs]
    if not matched: sys.exit("no two sessions with the same persona")
    texts = [pair_text(x, y) for x, y in matched]
    sheet = lambda one, two: f"# Evening 1\n\n{one}\n\n# Evening 2\n\n{two}"
    questions = [(question("critic", x), sheet(*order)) for (x, _), (one, two) in zip(matched, texts) for order in ((one, two), (two, one))]
    print(f"{len(matched)} pairs, each read in both orders")
    names = ready(names, questions, limit)
    said = answers(names, questions, lambda x: x.get("rather") in (1, 2))
    result, record = {}, []
    for name in names:
        count = result[name] = collections.Counter()
        print(f"\n== {name}")
        for k, (x, y) in enumerate(matched):
            both = [said[name, 2 * k], said[name, 2 * k + 1]]
            # In the second order the sides have changed places.
            chosen = [None if not s else "ab"[(s["rather"] - 1) ^ flip] for flip, s in enumerate(both)]
            verdict = "unanswered" if None in chosen else chosen[0] if chosen[0] == chosen[1] else "undecided"
            count[verdict] += 1
            count["first"] += sum(bool(s) and s["rather"] == 1 for s in both)
            print(f"{x['id']} | {y['id']}: {({'a': 'the first', 'b': 'the second'}).get(verdict, verdict)}")
            for flip, s in enumerate(both):
                if not s: continue
                record.append({"critic": name, "a": x["id"], "b": y["id"], "turned": bool(flip), "chose": chosen[flip], "said": s})
                print(f"    {s.get('why', '')}")
                for key in ("best", "worst"):
                    part = s.get(key) if isinstance(s.get(key), dict) else {}
                    here = part.get("evening") in (1, 2) and texts[k][(part["evening"] - 1) ^ flip]
                    at = play.place(part.get("quote") or "", play.places(here)) if here else None
                    if part.get("quote"): print(f"      {key}: {'[' + at + '] ' if at else '(not in the session) '}{part['quote']}")
    os.makedirs(f"{play.OUT}/critics", exist_ok=True)
    with open(f"{play.OUT}/critics/{time.strftime('%Y%m%d-%H%M%S')}.json", "w") as file: json.dump({"a": side_a, "b": side_b, "read": record}, file, indent=1, ensure_ascii=False)
    print(f"\n{'':28}{side_a[:22]:>24}{side_b[:22]:>24}{'undecided':>12}{'no answer':>12}{'took the first read':>22}")
    for name, count in result.items():
        read = 2 * sum(count[k] for k in ("a", "b", "undecided"))
        print(f"{name:28}{count['a']:>24}{count['b']:>24}{count['undecided']:>12}{count['unanswered']:>12}{str(count['first']) + ' of ' + str(read):>22}")
    return result

def check(ordinary, without, names, limit, pairs, agreed):
    """Who can tell the ordinary game from the same game without Jane."""
    result = compare(ordinary, without, names, limit, pairs, agreed)
    known = json.load(open(CRITICS))
    for name, count in result.items():
        read = count["a"] + count["b"] + count["undecided"]
        if count["unanswered"] or read < PAIRS: print(f"{name}: {read} pairs read of at least {PAIRS} and all: not settled, critics.json is left as it was"); continue
        known[name] = {"passed": count["a"] >= PASS * read, "right": count["a"], "wrong": count["b"], "undecided": count["undecided"], "on": time.strftime("%F")}
        print(f"{name}: {'passed' if known[name]['passed'] else 'NOT passed, not used'}: {count['a']} of {read}")
    with open(CRITICS, "w") as file: json.dump(known, file, indent=1); file.write("\n")

# ---- A person's marks -----------------------------------------------------------------------------

def moments(play_, most=50):
    """The session in pieces that a person can have an opinion of: something they did, what came of it, and
    what she said before the next. Of a long session, `most` spread evenly: five minutes of marking."""
    pieces = []
    for t, kind, text in replay.seen(play_, lines=12, width=160):
        if not pieces or kind in ("login", "command", "typed"): pieces.append([round(t, 1), text])
        else: pieces[-1][1] += "\n" + text
    if len(pieces) > most: pieces = [pieces[k * len(pieces) // most] for k in range(most)]
    return pieces

def key():
    """One key press."""
    old = termios.tcgetattr(sys.stdin)
    try: tty.setcbreak(sys.stdin); return sys.stdin.read(1)
    finally: termios.tcsetattr(sys.stdin, termios.TCSADRAIN, old)

def read_marks(folder):
    try: return json.load(open(f"{folder}/marks.json"))
    except OSError: return {}

def mark(name, key=key):
    """Shows a session's moments one by one. Kept after every key, so it can be left and taken up again."""
    s = load(name)
    if not s["play"] or s["play"]["start"] is None: sys.exit("nothing was played in this session")
    pieces, marks = moments(s["play"]), read_marks(s["folder"])
    at = next((k for k, (t, _) in enumerate(pieces) if str(t) not in marks), len(pieces))
    if at == len(pieces): at = 0  # All marked: once more from the start, to change some.
    while at < len(pieces):
        t, text = pieces[at]
        was = marks.get(str(t))
        # What is shown came from a recording: nothing in it may steer this terminal.
        print("\x1b[2J\x1b[H" + f"Moment {at + 1} of {len(pieces)}" + (f"   (marked: {was})" if was else "") + "\n\n" + re.sub(r"[^\n\t\x20-\x7e\xa0-\U0010ffff]", "", text) + "\n\n"
              + "Did you like it?   [l] liked   [d] disliked   [n] neither   [b] back   [q] stop here", flush=True)
        pressed = key().lower()
        if pressed in ("q", "", "\x04"): break
        if pressed == "b": at = max(0, at - 1); continue
        mark_ = {"l": "liked", "d": "disliked", "n": "neither", " ": "neither", "\n": "neither"}.get(pressed)
        if not mark_: continue
        marks[str(t)] = mark_
        with open(f"{s['folder']}/marks.json", "w") as file: json.dump(marks, file, indent=1)
        at += 1
    count = collections.Counter(marks.values())
    print("\x1b[2J\x1b[H" + ", ".join(f"{count[m]} {m}" for m in MARKS) + f", {len(pieces) - len(marks)} not marked. Kept in {s['folder']}/marks.json")

def against_guessing(pairs):
    """Of (the person's mark, the critic's): how often they agree, how often they would by guessing with the same
    habits, and how often somebody would who always gives the person's commonest mark."""
    n = len(pairs)
    person, critic = collections.Counter(p for p, _ in pairs), collections.Counter(c for _, c in pairs)
    return {"n": n, "agree": sum(p == c for p, c in pairs) / n, "guess": sum(person[m] * critic[m] for m in MARKS) / n**2,
            "commonest": max(person.values()) / n,
            "found": {m: (sum(p == c == m for p, c in pairs), person[m]) for m in ("liked", "disliked")}}

def agree(names, sessions, limit, agreed):
    folders = [folder_of(s) for s in sessions] or [os.path.dirname(f) for f in sorted(glob.glob(f"{play.OUT}/*/*/v*/marks.json"))]
    marked, questions = [], []
    for folder in folders:
        s, marks = load(folder), read_marks(folder)
        if not marks: print(f"left out: {s['id']}: not marked (fun.py mark)"); continue
        if not readable(s, agreed): continue
        pieces = moments(s["play"])
        marked.append((s, [marks.get(str(t)) for t, _ in pieces]))
        questions.append((question("critic-moments", s), "\n\n".join(f"## {k + 1}\n{text}" for k, (_, text) in enumerate(pieces))))
    if not marked: sys.exit("no marked session to compare with")
    names = ready(names, questions, limit)
    said = answers(names, questions, lambda x: sum(v in MARKS for v in x.values()) > 0)
    print(f"\n{len(marked)} sessions, {sum(m is not None for _, marks in marked for m in marks)} marked moments\n")
    print(f"{'':28}{'moments':>9}{'agrees':>9}{'guessing':>10}{'always the same':>17}{'liked, found':>14}{'disliked, found':>17}")
    for name in names:
        pairs = [(m, said[name, k][str(i + 1)]) for k, (_, marks) in enumerate(marked) if said[name, k]
                 for i, m in enumerate(marks) if m and said[name, k].get(str(i + 1)) in MARKS]
        if not pairs: print(f"{name:28} no answer"); continue
        x = against_guessing(pairs)
        found = {m: f"{a} of {b}" for m, (a, b) in x["found"].items()}
        print(f"{name:28}{x['n']:>9}{x['agree']:>9.0%}{x['guess']:>10.0%}{x['commonest']:>17.0%}{found['liked']:>14}{found['disliked']:>17}")
    print("\nguessing: a guesser who gives each mark as often as this critic does. always the same: one who gives the person's commonest mark every time.")

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("check", "compare", "agree"):
        p = commands.add_parser(name)
        if name == "agree": p.add_argument("sessions", nargs="*")
        else: p.add_argument("a"); p.add_argument("b"); p.add_argument("--pairs", type=int, default=10, help="at most so many")
        p.add_argument("--critics", metavar="MODEL[,MODEL]"); p.add_argument("--limit", type=float, metavar="DOLLARS", help="the most to spend on OpenRouter")
        p.add_argument("--agreed", action="store_true", help="the person who played agreed that models of other companies read their session")
    commands.add_parser("mark").add_argument("session")
    options = parser.parse_args()
    if options.command == "mark": mark(options.session)
    elif options.command == "agree": agree(critics(options.critics, True), options.sessions, options.limit, options.agreed)
    else: {"check": check, "compare": compare}[options.command](options.a, options.b, critics(options.critics, options.command == "compare"), options.limit, options.pairs, options.agreed)
