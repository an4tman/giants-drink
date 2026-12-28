"""Reads a recorded run (events.jsonl and screen.cast, see src/record.rs) back into what happened:
a list of moments in order, the transcript as text, and the numbers for play.py's report.

It works on any run folder, simulated or real, and on recordings from older builds: every event
kind that a build may lack (challenge, handover, remember, a suggestion's reason) is optional."""
import bisect, json, os, re, statistics

QUESTION = {"what", "whats", "what's", "how", "why", "who", "whos", "who's", "where", "when", "which", "can", "could", "do",
            "does", "did", "is", "are", "am", "should", "would", "will"}
TALK = QUESTION | {"i", "im", "i'm", "you", "your", "hello", "hi", "hey", "jane", "please", "help", "thanks", "thank", "ok",
                   "okay", "no", "yes", "nice", "this", "that", "tell", "show", "give", "stop", "leave"}

def read_events(run):
    events = []
    with open(os.path.join(run, "events.jsonl"), encoding="utf-8", errors="replace") as file:
        for line in file:
            try: events.append(json.loads(line))
            except ValueError: pass  # The last line of a run that was cut off may be half written.
    return events

# ---- The shell's output -------------------------------------------------------------------

ESCAPES = re.compile(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]|\x1b[()*+].|\x1b[ -/]*[0-~]")

def rows(text):
    """Terminal output as the lines it leaves on screen, one at a time: enough for a shell
    (backspaces, redrawn lines), not for programs that move about the screen."""
    lines, line, at = [], [], 0
    pos = 0
    while pos < len(text):
        c = text[pos]
        if c == "\x1b":
            m = ESCAPES.match(text, pos)
            if not m: pos += 1; continue
            code = m.group(0)
            pos = m.end()
            n = int((re.findall(r"\d+", code) or ["1"])[0]) if code.startswith("\x1b[") else 1
            if code in ("\x1b[K", "\x1b[0K"): del line[at:]
            elif code == "\x1b[2K": line = [" "] * at
            elif re.fullmatch(r"\x1b\[\d*P", code): del line[at:at + n]
            elif re.fullmatch(r"\x1b\[\d*@", code): line[at:at] = [" "] * n
            elif re.fullmatch(r"\x1b\[\d*C", code): at += n
            elif re.fullmatch(r"\x1b\[\d*D", code): at = max(0, at - n)
            elif re.fullmatch(r"\x1b\[[\d;]*[HJ]", code) and line: lines.append("".join(line)); line, at = [], 0
            continue
        pos += 1
        if c == "\n": lines.append("".join(line)); line, at = [], 0
        elif c == "\r": at = 0
        elif c == "\b": at = max(0, at - 1)
        elif c == "\t" or c >= " ":
            if at > len(line): line += [" "] * (at - len(line))
            line[at:at + 1] = [c]; at += 1
    lines.append("".join(line))
    return lines

def plain(text):
    return "\n".join(l.rstrip() for l in rows(text)).strip("\n")

class Cast:
    """screen.cast as one string that can be cut by time."""
    def __init__(self, run):
        self.times, self.starts, parts, size = [], [], [], 0
        try: file = open(os.path.join(run, "screen.cast"), encoding="utf-8", errors="replace")
        except OSError: file = []
        for n, line in enumerate(file):
            try: row = json.loads(line)
            except ValueError: continue
            if n == 0 or row[1] != "o": continue
            self.times.append(row[0]); self.starts.append(size)
            parts.append(row[2]); size += len(row[2])
        self.text = "".join(parts)
        # What full-screen programs draw is left out: it is not lines of text.
        self.full = []
        for m in re.finditer(r"\x1b\[\?(?:1049|47|1047)([hl])", self.text):
            if m.group(1) == "h": self.full.append([m.end(), len(self.text)])
            elif self.full and self.full[-1][1] == len(self.text): self.full[-1][1] = m.start()
        # One pair per command: where its output begins and ends (the prompt's OSC 133 marks).
        self.commands, begun = [], None
        for m in re.finditer(r"\x1b\]133;([CD])", self.text):
            if m.group(1) == "C": begun = m.start(); self.commands.append([begun, len(self.text)])
            elif begun is not None: self.commands[-1][1] = m.start(); begun = None

    def at(self, time):
        """The position just before the first output later than `time`."""
        k = bisect.bisect_right(self.times, time)
        return self.starts[k] if k < len(self.starts) else len(self.text)

    def cut(self, a, b):
        text, pos = "", a
        for start, end in self.full:
            if end <= a or start >= b: continue
            text += self.text[pos:max(pos, start)] + ("\r\n[a full-screen program is open]\r\n" if start >= a else "")
            pos = min(b, end)
        return plain(text + self.text[pos:b])

# ---- What the player said to her ----------------------------------------------------------

def spoken(text, exit_code):
    """The player has no way to talk to Jane but the command line: a comment, an `echo` with a
    sentence, or plain words that fail as a command. Returns None, "said" or "asked"."""
    text = (text or "").strip()
    if text.startswith("#"): words = text.lstrip("# ")
    elif m := re.fullmatch(r"echo\s+(?:-\w+\s+)?(.*)", text, re.S):
        words = m.group(1)
        quoted = re.fullmatch(r"'[^']*'|\"[^\"$`]*\"", words)
        if not quoted and re.search(r"[|<>$`;*/\\=]", words): return None
        words = words.strip("'\" ")
        if len(words.split()) < 3 and not (words.endswith("?") or words.lower().split(" ")[0].strip(",.!") in TALK): return None
    elif exit_code not in (0, None):
        words = text
        first = words.lower().split(" ")[0].strip(",.!?")
        if re.search(r"[|<>$`;*/\\=]|(^| )-", words) or not re.search(r"[a-z]", words, re.I): return None
        count = len(words.split())
        if not (words.endswith("?") or (count >= 3 and first in TALK) or (exit_code == 127 and (first in TALK or count >= 4))): return None
    # `who was ostler?` runs, and says nothing.
    elif re.fullmatch(r"[A-Za-z', ]+\?", text) and len(text.split()) >= 3 and text.lower().split()[0] in QUESTION: words = text
    else: return None
    if not re.search(r"[A-Za-z]", words): return None
    asked = "?" in words or re.split(r"[ ,]", words.lower())[0] in QUESTION
    return "asked" if asked else "said"

# ---- The run in order ---------------------------------------------------------------------

def replay(run):
    """The run as {moments, turns, start, end, end_reason}. A moment is a dict with `t` and `kind`:
    login, command, inside (a line typed into a running program), typed (a line that ran nothing,
    such as a comment), say, suggestion, challenge, design, handover, remember, trouble."""
    events, cast = read_events(run), Cast(run)
    start = next((e["t"] for e in events if e["type"] == "prompt_status"), None)
    end = next((e for e in reversed(events) if e["type"] == "session_end"), None)
    last = end["t"] if end else (events[-1]["t"] if events else 0)
    moments, turns = [], []
    if start is not None:
        moments.append({"t": start, "kind": "login", "text": cast.cut(0, cast.at(start - 0.001))})
    turn = None                 # Jane's turn now: from what she was told to the end of her answer.
    enter = seen_enter = None   # The last Enter, and the last one that an observation covers.
    line, pending = "", None    # What is on the command line, as far as the keys tell.
    command, count, enters = None, 0, []
    offers, held = {}, set()    # Which turn a suggestion was made in; which ones had to wait.
    reasons = {}

    def close(time, code):
        """Ends the running command and cuts its output at each line typed into it."""
        nonlocal command
        if command is None: return
        a, b = cast.commands[command["n"]] if command["n"] < len(cast.commands) else (cast.at(command["t"]), cast.at(time))
        cuts = [a] + [min(max(cast.at(t), a), b) for t in enters] + [b]
        command.update(exit=code, seconds=round(time - command["t"], 1), out=cast.cut(cuts[0], cuts[1]), kind="command")
        for k, t in enumerate(enters):
            moments.append({"t": t, "kind": "inside", "out": cast.cut(cuts[k + 1], cuts[k + 2])})
        command = None

    for e in events:
        t, kind = e["t"], e["type"]
        if kind == "key":
            name, data = e.get("name", ""), e.get("bytes", "")
            if name == "Enter":
                enter = t
                if command: enters.append(t)
                else: pending = (t, line.strip())
                line = ""
            elif name == "Backspace": line = line[:-1]
            elif name in ("Ctrl+C", "Ctrl+U"): line = ""
            elif name == "Ctrl+W": line = re.sub(r"\S+\s*$", "", line)
            elif e.get("note") == "accepted suggestion" or len(name) == 1 or name == "Space": line += data
        elif kind == "paste": line += e.get("text", "")
        elif kind == "command_start":
            pending, enters = None, []
            command = {"t": t, "n": count, "text": (e.get("text") or "").strip()}
            count += 1
            moments.append(command)
        elif kind == "prompt_status":
            if command: close(t, e.get("exit"))
            elif pending and pending[1]:
                # Enter on a line that ran nothing: a comment, or a syntax error.
                out = cast.cut(cast.at(pending[0]), cast.at(t - 0.0005))
                moments.append({"t": pending[0], "kind": "typed", "text": pending[1], "exit": e.get("exit"), "out": out})
            pending = None
        elif kind == "observation" and e.get("trigger") == "enter": seen_enter = enter
        elif kind in ("observation_sent", "design_delivered"):
            trigger = "design" if kind == "design_delivered" else e.get("trigger", "?")
            turn = {"t": t, "trigger": trigger, "enter": seen_enter if trigger == "enter" else None, "says": [], "end": None}
            turns.append(turn)
            if trigger == "design": moments.append({"t": t, "kind": "design", "text": e.get("text", "")})
        elif kind == "thinking" and not e.get("on"):
            if turn: turn["end"] = t
        elif kind == "say":
            # A suggestion's comment shows with it, which may be in a later turn than it was made.
            mine = offers.get(e.get("text"), turn) if e.get("via") == "suggestion" else turn
            if mine: mine["says"].append((t, e.get("text", ""), e.get("text") in held))
            moments.append({"t": t, "kind": "say", "text": e.get("text", ""), "trigger": mine["trigger"] if mine else "?", "via": e.get("via")})
        elif kind == "suggestion":
            if e["action"] == "held": held.add(e.get("comment"))
            moments.append({"t": t, "kind": "suggestion", "action": e["action"], "command": e.get("command", ""), "key": e.get("key"),
                            "reason": reasons.get(e.get("command"))})
        elif kind == "tool_call":
            name, given = e.get("name"), e.get("input") or {}
            if name == "suggest":
                offers[given.get("comment")] = turn
                reasons[(given.get("command") or "").strip()] = given.get("reason")
            elif name == "remember": moments.append({"t": t, "kind": "remember", "text": json.dumps(given, ensure_ascii=False)})
        elif kind == "challenge":
            moments.append({"t": t, "kind": "challenge", "action": e.get("action", "?"), "name": e.get("name", ""), "how": e.get("how") or ""})
        elif kind in ("handover", "remember"):
            rest = {k: v for k, v in e.items() if k not in ("t", "type")}
            moments.append({"t": t, "kind": kind, "text": json.dumps(rest, ensure_ascii=False)})
        elif kind in ("error", "notice"):
            moments.append({"t": t, "kind": "trouble", "what": kind, "text": e.get("message") or e.get("text") or ""})
    close(last, None)
    # A tool call and an event of its own may both say the same thing was remembered.
    if any(e["type"] == "remember" for e in events):
        called = {id(m) for m in moments if m["kind"] == "remember" and m["t"] not in {e["t"] for e in events if e["type"] == "remember"}}
        moments = [m for m in moments if id(m) not in called]
    moments.sort(key=lambda m: m["t"])
    return {"moments": moments, "turns": turns, "start": start, "last": last, "end_reason": end.get("reason") if end else None}

# ---- The transcript -----------------------------------------------------------------------

def clip(text, lines, width):
    rows = [r if len(r) <= width else r[:width] + "…" for r in text.split("\n") if r.strip()]
    if len(rows) > lines:
        tail = lines // 3
        rows = rows[:lines - tail] + [f"[... {len(rows) - lines} more lines ...]"] + (rows[-tail:] if tail else [])
    return "\n".join("    " + r for r in rows)

def clock(seconds):
    return f"{int(seconds) // 60:d}:{int(seconds) % 60:02d}"

def transcript(play, lines=14, width=160, steps=None, private=True):
    """The run as text. `steps` is the simulated player's log; its thoughts are shown unless
    `private` is off, which is what a judge gets: only what could be seen."""
    start = play["start"] or 0
    rows = [(m["t"], 1, m) for m in play["moments"]]
    if private: rows += [(s["t"], 0, {"kind": "thought", **s}) for s in steps or [] if s.get("thought")]
    rows.sort(key=lambda r: r[:2])
    out = []
    for t, _, m in rows:
        kind, at = m["kind"], f"[{clock(max(0, t - start))}] "
        if kind == "login": out.append(clip(m["text"], lines, width))
        elif kind == "command":
            code = "" if m.get("exit") in (0, None) else f"   (exit {m['exit']})"
            out.append(f"{at}$ {m['text']}{code}\n{clip(m.get('out', ''), lines, width)}")
        elif kind == "typed": out.append(f"{at}$ {m['text']}\n{clip(m['out'], lines, width)}")
        elif kind == "inside":
            if m["out"].strip(): out.append(f"{at}(typed into the running program)\n{clip(m['out'], lines, width)}")
        elif kind == "say":
            why = {"enter": "", "stall": " (after they sat idle)", "design": " (unprompted)"}.get(m["trigger"], "")
            out.append(f"{at}JANE{why}: {m['text']}")
        elif kind == "suggestion":
            what = {"shown": "JANE SUGGESTS", "accepted": "TAB: they took the suggestion"}.get(m["action"])
            if not what and not private: continue
            reason = f" [reason: {m['reason']}]" if private and m.get("reason") and m["action"] == "shown" else ""
            out.append(f"{at}{what or 'suggestion ' + m['action']}: `{m['command']}`{reason}" + (f" ({m['key']})" if m.get("key") else ""))
        elif kind == "challenge":
            out.append(f"{at}CHALLENGE {m['action'].upper()}: {m['name']}" + (f" ({m['how']})" if m["how"] else ""))
        elif kind == "trouble":
            if private or m["what"] == "notice": out.append(f"{at}{m['what'].upper()}: {m['text'][:200]}")
        elif kind == "thought":
            mood = f"interest {m.get('interest', '?')}" + (", stuck" if m.get("stuck") else "")
            out.append(f"{at}  ~ {m['thought']} ({mood})")
        elif private: out.append(f"{at}{kind.upper()}: {' '.join(m['text'].split())[:220]}")
    if private: out.append(f"[{clock(play['last'] - start)}] END: {play['end_reason'] or 'the recording stops'}")
    return "\n".join(row.rstrip("\n") for row in out if row.strip())

def seen(play, lines=9, width=140, until=None, steps=None):
    """The run as somebody at the screen saw it, as [(time from the start, kind, text)]: no name for Jane,
    who has none in the game, and none of the marks that only the recording has. `until` cuts it."""
    start, out = play["start"] or 0, []
    rows = [(m["t"], 1, m) for m in play["moments"]] + [(s["t"], 0, {"kind": "thought", **s}) for s in steps or [] if s.get("thought")]
    for t, _, m in sorted(rows, key=lambda r: r[:2]):
        t, kind = max(0, t - start), m["kind"]
        if until is not None and t > until: break
        result = clip(m.get("out") or "", lines, width)
        if kind == "login": text = clip(m["text"], lines, width)
        elif kind == "command": text = f"$ {m['text']}" + (f"   (exit {m['exit']})" if m.get("exit") else "") + "\n" + result
        elif kind == "typed": text = f"$ {m['text']}\n{result}"
        elif kind == "inside" and result: text = f"(typed into the running program)\n{result}"
        elif kind == "say": text = f"(a small face drawn on the screen says) {m['text']}"
        elif kind == "suggestion" and m["action"] == "shown": text = f"(in grey on the command line, not typed) {m['command']}"
        elif kind == "suggestion" and m["action"] == "accepted": text = f"(Tab: the grey text is typed in) {m['command']}"
        elif kind == "thought": text = f"  ~ {m['thought']}"
        else: continue
        out.append((t, kind, f"[{clock(t)}] {text}".rstrip("\n")))
    return out

# ---- The numbers --------------------------------------------------------------------------

def numbers(play):
    moments, turns = play["moments"], play["turns"]
    of = lambda kind: [m for m in moments if m["kind"] == kind]
    commands, says, offers = of("command"), of("say"), of("suggestion")
    n = {"minutes": (play["last"] - play["start"]) / 60 if play["start"] is not None else 0.0, "commands": len(commands),
         "start_wait": play["start"] or play["last"]}
    # A challenge counts once for each thing that became of it, however often that is said.
    marks = of("challenge")
    n["marked"] = bool(marks)
    for action in ("started", "solved", "helped", "dropped"):
        n[action] = len({m["name"] for m in marks if m["action"] == action})
    n["shown"] = sum(m["action"] == "shown" for m in offers)
    n["accepted"] = sum(m["action"] == "accepted" for m in offers)
    # Sent the suggestion away and then typed the same thing: taken, by hand.
    n["by_hand"] = 0
    for m in offers:
        if m["action"] == "dismissed":
            after = next((c for c in commands if c["t"] > m["t"]), None)
            n["by_hand"] += bool(after and after["text"].split() == m["command"].split())
    n["reasons"] = [m["reason"] for m in offers if m["action"] == "shown" and m.get("reason")]
    n["says"] = len(says)
    n["says_by"] = {k: sum(m["trigger"] == k for m in says) for k in ("enter", "finished", "stall", "design", "session_start")}
    n["stalls"] = sum(turn["trigger"] == "stall" for turn in turns)
    n["stalls_spoken"] = sum(turn["trigger"] == "stall" and bool(turn["says"]) for turn in turns)
    # From Enter to her first word about it. A suggestion that waited for an empty line is not
    # her being slow, so it is left out.
    n["waits"] = [turn["says"][0][0] - turn["enter"] for turn in turns if turn["enter"] and turn["says"] and not turn["says"][0][2]]
    # Lines spoken to her, and whether she spoke in the turn that first saw each.
    n["said"] = n["asked"] = n["heard"] = n["answered"] = 0
    n["unanswered"] = []
    for m in commands + of("typed"):
        how = spoken(m["text"], m.get("exit"))
        if not how: continue
        n[how] += 1
        turn = next((turn for turn in turns if turn["trigger"] != "design" and turn["enter"] and turn["enter"] >= m["t"] - 0.5), None)
        if turn is None or (turn["end"] is None and not turn["says"]): continue  # The session ended first.
        n["heard"] += 1
        if turn["says"]: n["answered"] += 1
        else: n["unanswered"].append(m["text"])
    trouble = of("trouble")
    n["errors"] = sum(m["what"] == "error" for m in trouble)
    n["notices"] = sum(m["what"] == "notice" for m in trouble)
    n["trouble"] = sorted({m["text"][:120] for m in trouble})
    n["handovers"], n["remembered"], n["designs"] = len(of("handover")), len(of("remember")), len(of("design"))
    return n

# ---- How it was typed ---------------------------------------------------------------------

def notches(events):
    """The Up and Down keys that were a notch of the mouse wheel, by id: a terminal sends several
    for one notch, at the same instant. A key held down repeats some 20 ms apart or slower."""
    keys, found = [e for e in events if e["type"] == "key"], set()
    for a, b in zip(keys, keys[1:]):
        if a.get("name") == b.get("name") and a.get("name") in ("Up", "Down") and b["t"] - a["t"] < 0.005: found |= {id(a), id(b)}
    return found

def typing(run):
    """How the player's hands worked, counted over the keys pressed at the shell prompt: not those
    that went to a running program, not the ones the game keeps for itself (paging back, and the
    Tab that takes a suggestion), and not the mouse wheel. Counts and times only, never what was typed."""
    n = {"runs": 1, "keys": 0, "commands": 0, "failed": 0, "erased": [], "tabs": 0, "history": 0, "cleared": 0, "lines": [], "gaps": []}
    prompt, running, last, line, erasing = False, False, None, 0, 0
    events = read_events(run)
    wheel = notches(events)
    for e in events:
        kind = e["type"]
        if kind == "command_start": prompt, running, last = False, True, None; n["commands"] += 1
        elif kind == "prompt_status":
            # The prompt also comes back after an empty line, and then repeats the old status.
            n["failed"] += running and e.get("exit") not in (0, None)
            prompt, running, last, line = True, False, None, 0
        if kind != "key" or not prompt or e.get("note") or id(e) in wheel: continue
        name = e.get("name", "")
        n["keys"] += 1; line += 1
        if name == "Backspace": erasing += 1
        elif erasing: n["erased"].append(erasing); erasing = 0
        n["tabs"] += name == "Tab"
        n["history"] += name in ("Up", "Down")
        n["cleared"] += name in ("Ctrl+U", "Ctrl+C") and line > 1
        # Time between keys of one line. Longer than three seconds is thinking, not typing.
        if last is not None and e["t"] - last < 3: n["gaps"].append((e["t"] - last) * 1000)
        last = e["t"]
        if name == "Enter":
            if line > 1: n["lines"].append(line)
            last, line = None, 0
    if erasing: n["erased"].append(erasing)
    return n

def hands(runs):
    """The table's column for these recordings: [(title, value as text)]."""
    n = {}
    for one in map(typing, runs):
        for key, value in one.items(): n[key] = n[key] + value if key in n else value
    def share(a, b, form): return form.format(a / b) if b else "-"
    gaps = sorted(n["gaps"])
    even = len(gaps) > 1
    return [
        ("recordings", str(n["runs"])), ("commands", str(n["commands"])), ("keys at the prompt", str(n["keys"])),
        ("erasures per 100 keys", share(100 * sum(n["erased"]), n["keys"], "{:.1f}")),
        ("erased at a time", share(sum(n["erased"]), len(n["erased"]), "{:.1f}")),
        ("Tab per command", share(n["tabs"], n["commands"], "{:.2f}")),
        ("Up or Down per command", share(n["history"], n["commands"], "{:.2f}")),
        ("lines cleared per 100 commands", share(100 * n["cleared"], n["commands"], "{:.1f}")),
        ("keys per command", share(n["keys"], n["commands"], "{:.0f}")),
        ("  median line", f"{statistics.median(n['lines']):.0f}" if n["lines"] else "-"),
        ("commands that fail", share(n["failed"], n["commands"], "{:.0%}")),
        ("time between keys, ms: median", f"{statistics.median(gaps):.0f}" if gaps else "-"),
        ("  one in ten is longer than", f"{gaps[int(0.9 * (len(gaps) - 1))]:.0f}" if gaps else "-"),
        ("  unevenness (sd / mean)", share(statistics.pstdev(gaps), statistics.mean(gaps), "{:.2f}") if even else "-"),
    ]
