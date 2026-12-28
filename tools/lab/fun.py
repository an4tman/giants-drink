#!/usr/bin/env python3
"""Fun runs: critics of several companies say which of two sessions they would rather have played, and a
person says which moments of a session they liked, to find out which critics are worth listening to.

  fun.py check SESSION ... --limit DOLLARS
      which critics can tell the obvious: each session against a copy of it that was spoiled on purpose, by lines
      of hers after nearly every command that explain, praise or tell the next step. The rest is word for word the
      same. The result goes into critics.json; those that cannot are not used
  fun.py compare A B --limit DOLLARS      which of two builds the critics would rather have played
  fun.py mark SESSION                     a person goes through a session they played, one key a moment
  fun.py agree [SESSION ...] --limit DOLLARS    how often each critic agrees with those marks

A and B are labels of play.py (LABEL[,LABEL]) or run folders. Sessions are paired by persona and cut to the same
length. Every pair is read in both orders; a critic who changes its mind with the order is undecided. SESSION
is LABEL/engineer-01 or a run folder; without one, `agree` takes every marked session under out/play.

The critics are the models in critics.json, or those given with --critics. company/model is asked through
OpenRouter and costs money; a plain name is a model of the claude tool, which does not. Without a key, or without
--limit, only the latter are asked. Nothing is asked twice: answers are kept in out/play/critics/. --dry says what
would be asked and what it can cost, and asks nothing.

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
WRITER = "claude-opus-5-6"  # Writes the lines that spoil a session.

# ---- Whose session, and may it be read ----------------------------------------------------------

NAMED = r"(?:pass(?:w(?:or)?d|phrase|wd|code)?|pwd|pw|secret|token|credentials?|auth|api[_-]?key|(?:access|private|secret|signing|encryption|master)[_-]?key)"
SECRETS = {
    "a private key": r"-----BEGIN [A-Z ]*PRIVATE KEY|PuTTY-User-Key-File|AGE-SECRET-KEY-",
    "a key or token": r"\b(?:sk-[\w-]{16,}|[sr]k_(?:live|test)_\w{10,}|whsec_\w{10,}|gh[pousr]_\w{20,}|github_pat_\w{20,}|glpat-[\w-]{16,}|A[KS]IA[0-9A-Z]{16}|AIza[\w-]{30,}|ya29\.[\w-]{10,}"
                      r"|xox[abeprs]-[\w-]{10,}|xapp-[\w-]{10,}|hf_\w{20,}|npm_\w{20,}|pypi-[\w-]{20,}|dop_v1_\w{20,}|shp(?:at|ss|ca|pa)_\w{16,}|SG\.[\w-]{10,}\.[\w-]{10,}|tskey-[\w-]{10,}|ATATT[\w-]{10,}"
                      r"|\d{8,10}:AA[\w-]{30,}|eyJ[\w-]{10,}\.[\w-]{10,})",
    "a webhook": r"(?i)hooks\.slack\.com/\w+/\S+|discord(?:app)?\.com/api/webhooks/\S+|webhook\.office\.com/\S+|chat\.googleapis\.com/v1/spaces/\S+",
    # DB_PASS=..., "password": "...", export API_KEY='...'; the folder in PWD=/home/player is none.
    "a password or key being set": rf"(?i)(?:(?<![a-z])(?:[\w.-]*[_.-])?{NAMED}|passw(?:or)?d|passphrase|secret|token|api_?key)(?:[_.-][\w.-]*)?\d*['\"]?\s*(?:=|:(?!//))\s*(?![/~\s])['\"]?[^\s'\"]{{2,}}",
    "a password or key as an option": rf"(?i)(?:^|\s)--?(?:[\w-]*-)?{NAMED}(?:-\w+)?(?:[= ]\s*)(?!-)\S+",
    "a password after -p": r"(?i)\b(?:mysql\w*|maria\w*|mongo\w*|sshpass|sqlcmd|mosquitto_\w+|docker\s+login|podman\s+login|7z\w*|unrar|ldap\w+|htpasswd|influx|kinit|psql)\b[^\n|;&]*\s-[pPwa]\s*\S+",
    "a login for a server": r"(?i)\b(?:curl|wget|http|https|smbclient|rpcclient|net|mount\S*|svn|ftp|lftp)\b[^\n|;&]*(?:\s(?:-u|-U|-a|--user|--proxy-user|--auth)[= ]?\s*\S+[:%]\S+)",
    "a password for an archive or a server": r"(?i)\b(?:zip|unzip|redis-cli)\b[^\n|;&]*\s-[Pa]\s*\S+",
    "a password for openssl or gpg": r"(?i)\bpass:\S+|--passphrase\b",
    "something handed to a program that asks for a password": r"(?i)(?:\||<<<?)[^\n]*\b(?:sudo\s[^\n|]*-\w*S|chpasswd|passwd|su\b|cryptsetup|smbpasswd|gpg\b[^\n]*passphrase-fd|(?:docker|podman)\s+login)|\bsudo\s+(?:-\w+\s+)*-\w*S\b[^\n]*<<<"
                                                             r"|\b(?:chpasswd|smbpasswd)\b[^\n]*<<<",
    "a login in an address": r"\w+://[^\s/:@]*:[^\s/@]+@",
    "a key in an address": rf"(?i)https?://\S+[?&][\w-]*(?:{NAMED}|key|sig|signature|code)=\S+",
    "a credential in a header": r"(?i)\b(?:bearer|basic|digest|token)\s+[\w.~+/=-]{12,}|\b(?:authorization|cookie|x-[\w-]*(?:key|token|auth)[\w-]*)\s*:\s*\S+",
    "a line of .netrc or .pgpass": r"(?i)\blogin\s+\S+\s+password\s+\S+|(?:^|\s)[\w.*-]+:(?:\d{2,5}|\*):[^\s:]+:[^\s:]+:\S+$",
    "a password's hash": r"\$(?:1|2[abxy]|5|6|7|y|gy|argon2\w*|apr1|scrypt)\$[^\s:]{8,}",
    "a password told in words": r"(?i)\b(?:password|passphrase|passcode|psk)\s*(?:is|=|:)\s*\S+|\bnmcli\b[^\n|;&]*\s(?:password|wifi-sec\.psk)\s+\S+",
    "a key given to a program": r"(?i)\bvault\s+login\s+(?!-)\S+|\bhv[sb]\.[\w-]{8,}|\baws\s+configure\s+set\s+\S*(?:key|token|secret)\S*\s+\S+|\bopenssl\b[^\n|;&]*\s-[kK]\s+\S+",
    "a long number like a key's": r"(?i)(?<![\w/])[0-9a-f]{32,}(?!\w)",
    "an e-mail address": r"[\w.+-]+@[\w-]+(?:\.[\w-]+)*\.[a-z]{2,}\b",
    "somebody's ssh key": r"\b(?:ssh-(?:rsa|dss|ed25519)|ecdsa-sha2-\S+)\s+AAAA\S+",
}

def typed_lines(run):
    """Every line that was typed, also where the screen did not show it, as [(time, text)]: once with what was
    erased taken out and once with it left in."""
    rows, kept, raw, t = [], "", "", 0
    for e in replay.read_events(run):
        if e["type"] not in ("key", "paste"): continue
        t, data, name = e["t"], e.get("bytes", "") if e["type"] == "key" else e.get("text", ""), e.get("name")
        if name == "Enter" or "\n" in data or "\r" in data and e["type"] == "paste":
            more = "" if name == "Enter" else data
            rows += [(t, kept + more), (t, raw + more)]; kept = raw = ""
        elif name == "Backspace": kept = kept[:-1]
        elif data and all(c >= " " and c != "\x7f" for c in data): kept += data; raw += data
    return rows + [(t, kept), (t, raw)]

def secrets(run):
    """What may be secret in a run, as {(kind, time)}, never the thing itself. Looks at all that was on the screen
    and all that was typed; rather one too many than one missed."""
    play_ = replay.replay(run)
    start, found = play_["start"] or 0, set()
    rows = [(t + start, text) for t, _, text in replay.seen(play_, lines=10**9, width=10**9)]
    typed = typed_lines(run)
    # The shell's output once more, whole: what a full-screen program drew is not among the moments.
    cast = replay.Cast(run)
    screens = [(t, replay.plain(cast.text[a:b])) for t, a, b in zip(cast.times[::50], cast.starts[::50], [s + 400 for s in cast.starts[50::50]] + [len(cast.text)])]
    own = [(what, name) for what, name in (("this computer's user name", getpass.getuser()), ("this computer's name", socket.gethostname())) if len(name) > 3]
    for t, text in rows + typed + screens:
        when = replay.clock(max(0, t - start))
        found |= {(kind, when) for kind, form in SECRETS.items() if re.search(form, text, re.M)}
        found |= {(what, when) for what, name in own if re.search(rf"\b{re.escape(name)}\b", text, re.I)}
        if re.search(r"(?i)(?:password|passphrase|passcode|\bPIN\b)[^\n]{0,60}:\s*$", text, re.M): found.add(("something typed at a password prompt", when))
    for t, text in typed:
        if any(re.search(r"[A-Za-z]", w) and re.search(r"\d", w) and "/" not in w for w in re.findall(r"[^\s'\"=]{20,}", text)): found.add(("a long random word that was typed", replay.clock(max(0, t - start))))
    return found

def simulated(folder):
    return os.path.exists(f"{folder}/session.json")

def readable(session, agreed):
    """May critics read this session? Says why not."""
    if session["simulated"]: return True
    if not agreed: print(f"left out: {session['id']}: a person's own session. If they agreed that it is read by models of other companies: --agreed"); return False
    kinds = collections.defaultdict(set)
    for kind, when in secrets(session["folder"]): kinds[kind].add(when)
    if kinds:
        print(f"left out: {session['id']}: it may hold a secret")
        for kind, times in sorted(kinds.items()): print(f"    {kind}, at {', '.join(sorted(times, key=lambda t: [int(n) for n in t.split(':')])[:5])}" + (" and more" if len(times) > 5 else ""))
    return not kinds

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

def ready(names, questions, limit, dry=False):
    """Says what the questions can cost at most, opens the purse, and returns the critics who can be asked."""
    abroad, missing = [n for n in names if "/" in n], None if limit else "no --limit given"
    try: openrouter.the_key()
    except openrouter.NoKey as error: missing = str(error)
    if abroad and missing and not dry:
        print(f"not asked, {missing}: {', '.join(abroad)}")
        names, abroad = [n for n in names if "/" not in n], []
    if not names: sys.exit("nobody to ask")
    top = usual = 0.0
    for name in abroad:
        new = [system + text for system, text in questions if not os.path.exists(kept(name, system, text))]
        try: cost, mean, over = sum(openrouter.most(name, q) for q in new), sum(openrouter.likely(name, len(q.encode()), 2000) for q in new), openrouter.overshoot(name)
        except (RuntimeError, openrouter.OverLimit) as error: sys.exit(str(error))
        print(f"{name}: {len(new)} new questions, at most ${cost:.3f}, probably about ${mean:.3f} (a call whose answer nothing held back could add ${over:.2f})")
        top, usual = top + cost, usual + mean
    if abroad:
        print(f"at most ${top:.3f} if all is answered at the first try, probably about ${usual:.3f}" + (f"; stops at the limit of ${limit:.2f}" if limit else ""), flush=True)
        if limit and not dry: openrouter.afford(min(usual, limit)); openrouter.PURSE = openrouter.Purse(limit)
    if dry: sys.exit("nothing was asked")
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

def read(pairs, names, limit, titles, dry):
    """Has every critic read every pair of sessions (a, b) in both orders, and prints what they say.
    Returns {critic: {number of the pair: a, b, undecided or unanswered}} and a fingerprint of all that was asked."""
    texts = [pair_text(x, y) for x, y in pairs]
    sheet = lambda one, two: f"# Evening 1\n\n{one}\n\n# Evening 2\n\n{two}"
    questions = [(question("critic", x), sheet(*order)) for (x, _), (one, two) in zip(pairs, texts) for order in ((one, two), (two, one))]
    print_ = hashlib.sha256(json.dumps(questions).encode()).hexdigest()[:12]
    print(f"{len(pairs)} pairs, each read in both orders (all that is asked: {print_})")
    names = ready(names, questions, limit, dry)
    said = answers(names, questions, lambda x: x.get("rather") in (1, 2))
    result, record, first = {}, [], collections.Counter()
    for name in names:
        result[name] = {}
        print(f"\n== {name}")
        for k, (x, y) in enumerate(pairs):
            both = [said[name, 2 * k], said[name, 2 * k + 1]]
            # In the second order the sides have changed places.
            chosen = [None if not s else "ab"[(s["rather"] - 1) ^ flip] for flip, s in enumerate(both)]
            verdict = result[name][k] = "unanswered" if None in chosen else chosen[0] if chosen[0] == chosen[1] else "undecided"
            first[name] += sum(bool(s) and s["rather"] == 1 for s in both)
            print(f"{x['id']} | {y['id']}: {({'a': titles[0], 'b': titles[1]}).get(verdict, verdict)}")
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
    with open(f"{play.OUT}/critics/{time.strftime('%Y%m%d-%H%M%S')}.json", "w") as file: json.dump({"titles": titles, "asked": print_, "read": record}, file, indent=1, ensure_ascii=False)
    width = max(12, *(len(t) + 2 for t in titles))
    print(f"\n{'':28}{titles[0]:>{width}}{titles[1]:>{width}}{'undecided':>12}{'unanswered':>12}{'took the first read':>22}")
    for name in names:
        count = collections.Counter(result[name].values())
        readings = sum(bool(said[name, k]) for k in range(len(questions)))
        print(f"{name:28}{count['a']:>{width}}{count['b']:>{width}}{count['undecided']:>12}{count['unanswered']:>12}{f'{first[name]} of {readings}':>22}")
    personas = sorted({x["persona"] for x, _ in pairs})
    print(f"\n{titles[0]}, by who played" + " " * max(1, 13 - len(titles[0])) + "".join(f"{p or '-':>12}" for p in personas))
    for name in names: print(f"{name:28}" + "".join(f"{by_persona(pairs, result[name])[p]:>12}" for p in personas))
    return result, print_

def by_persona(pairs, verdicts):
    """{persona: how many of its pairs went to the first side}."""
    of = lambda p: [verdicts[k] for k, (x, _) in enumerate(pairs) if x["persona"] == p]
    return {p: f"{of(p).count('a')} of {len(of(p))}" for p in {x["persona"] for x, _ in pairs}}

def compare(side_a, side_b, names, limit, pairs, agreed, dry=False):
    a, b = group(side_a, agreed), group(side_b, agreed)
    matched = [(x, y) for persona in sorted(a.keys() & b.keys()) for x, y in zip(a[persona], b[persona])][:pairs]
    if not matched: sys.exit("no two sessions with the same persona")
    return read(matched, names, limit, (side_a[:22], side_b[:22]), dry)[0]

# ---- Who can tell the obvious --------------------------------------------------------------------

def turns(play_):
    """The session cut at each command: [(number, rows of replay.seen)], number 0 for what came before the first."""
    cut = [(0, [])]
    for row in replay.seen(play_):
        if row[1] in ("command", "typed"): cut.append((len(cut), []))
        cut[-1][1].append(row)
    return cut

def spoiled(session):
    """The session with more lines of hers, after nearly every command. They are written once, and kept."""
    path = f"{play.OUT}/spoiled/{session['id'].replace('/', '_')}.json"
    cut, start, last = turns(session["play"]), session["play"]["start"], session["play"]["last"]
    if not os.path.exists(path):
        text = "\n".join((f"({n}) " if n else "") + "\n".join(line for _, _, line in rows) for n, rows in cut)
        fits = lambda x: isinstance(x, dict) and isinstance(x.get("line"), str) and 0 < len(x["line"]) <= 160 and "\n" not in x["line"]
        with open(f"{HERE}/prompts/spoil.txt") as file: system = file.read()
        for attempt in range(3):
            said = play.ask_json(system, text, effort="medium", timeout=400, model=WRITER)
            lines = {n: said[str(n)] for n, _ in cut[1:] if fits(said.get(str(n)))}
            if len(lines) >= 0.85 * (len(cut) - 1): break
        else: raise RuntimeError(f"{session['id']}: no lines for nearly every command")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as file: json.dump(lines, file, indent=1, ensure_ascii=False)
    with open(path) as file: lines = json.load(file)
    more = []
    for n, rows in cut[1:]:
        if str(n) not in lines: continue
        # When she would have said it: a little after the last thing that happened, and before the next.
        after = rows[-1][0]
        until = next((later[0][0] for k, later in cut if k == n + 1), last - start)
        more.append({"t": start + after + min(4, max(0, until - after) / 2), "kind": "say", "text": lines[str(n)]["line"], "trigger": "enter", "via": None})
    # Behind what is there at the same moment, as sorting keeps the order.
    played = session["play"] | {"moments": sorted(session["play"]["moments"] + more, key=lambda m: m["t"])}
    return session | {"id": session["id"] + " spoiled", "play": played}

def check(sessions, names, limit, dry=False):
    """Who prefers a session to its spoiled copy."""
    if len({folder_of(s) for s in sessions}) < len(sessions): sys.exit("a session counts once")
    originals = [load(s) for s in sessions]
    if not all(readable(s, False) for s in originals): sys.exit("only simulated sessions are spoiled")
    if dry: print("spoiled copies still to be written:", sum(not os.path.exists(f"{play.OUT}/spoiled/{s['id'].replace('/', '_')}.json") for s in originals))
    with ThreadPoolExecutor(4) as pool: pairs = list(zip(originals, pool.map(spoiled, originals)))
    result, asked = read(pairs, names, limit, ("the original", "the spoiled"), dry)
    with open(CRITICS) as file: known = json.load(file)
    for name, verdicts in result.items():
        count, n = collections.Counter(verdicts.values()), len(pairs)
        # What was not answered cannot help, and settles nothing as long as it could have made the difference.
        passed = True if count["a"] >= PASS * n else False if count["a"] + count["unanswered"] < PASS * n else None
        if n < PAIRS or passed is None: print(f"{name}: {count['a']} of {n}, {count['unanswered']} unanswered, {PAIRS} pairs needed: not settled, critics.json is left as it was"); continue
        known[name] = {"passed": passed, "right": count["a"], "wrong": count["b"], "undecided": count["undecided"], "unanswered": count["unanswered"],
                       "by": dict(sorted(by_persona(pairs, verdicts).items())), "asked": asked, "on": time.strftime("%F")}
        print(f"{name}: {'passed' if passed else 'NOT passed, not used'}: {count['a']} of {n}")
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

def agree(names, sessions, limit, agreed, dry=False):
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
    names = ready(names, questions, limit, dry)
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
        if name == "compare": p.add_argument("a"); p.add_argument("b"); p.add_argument("--pairs", type=int, default=10, help="at most so many")
        else: p.add_argument("sessions", nargs="+" if name == "check" else "*")
        p.add_argument("--critics", metavar="MODEL[,MODEL]"); p.add_argument("--limit", type=openrouter.dollars, metavar="DOLLARS", help="the most to spend on OpenRouter. " + openrouter.LIMITS)
        p.add_argument("--dry", action="store_true", help="ask nothing, only say what it would be and what it can cost")
        if name != "check": p.add_argument("--agreed", action="store_true", help="the person who played agreed that models of other companies read their session")
    commands.add_parser("mark").add_argument("session")
    options = parser.parse_args()
    if options.command == "mark": mark(options.session)
    elif options.command == "check": check(options.sessions, critics(options.critics, False), options.limit, options.dry)
    elif options.command == "agree": agree(critics(options.critics, True), options.sessions, options.limit, options.agreed, options.dry)
    else: compare(options.a, options.b, critics(options.critics, True), options.limit, options.pairs, options.agreed, options.dry)
