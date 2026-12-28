#!/usr/bin/env python3
"""Whole sessions of the real game, played by a model, and a report on how they went.

lab.py judges what the prompts write; this measures play. The player is a small model that is
shown what a person would see (the screen, what they have done, how long they have been stuck)
and answers with what they type. It may get bored and leave.

  play.py run --bin PATH --persona X[,Y] --runs N --label NAME [--env K=V ...]
              [--visits K] [--minutes M] [--commands C] [--jobs J] [--size COLSxROWS]
              [--scene FILE.json] [--page FILE] [--player MODEL --limit DOLLARS]
      N sessions per persona (players/X.txt, or lives/X.txt: people with a life, for fun runs). --visits plays K in a row that share a runs folder,
      so that the player comes back to the machine they left.
      --scene starts the first visit on that scene (`giant.py seed` makes one), --page gives her
      that page about the player. A label is one build with one set of --env.
      --player openai/... has another company's model play, through OpenRouter, up to --limit.
  play.py report LABEL[,LABEL]    numbers from the recordings, side by side
  play.py judge LABEL[,LABEL] [--reps R]    blind judges read and score the transcripts
  play.py hands WHAT...    how the typing went at the shell prompt, a column for each: a label, one
      persona of it (LABEL/engineer), any folder with recordings in it, or a quoted pattern of
      folders. Statistics only, never what was typed.
  play.py show SESSION [--public]   one session as text: LABEL/engineer-01, or any run folder

report and judge also take a run folder in place of a label. Results: out/play/LABEL/.
Everything runs on the local claude tool (your Claude sign-in), never on the paid API; only a
--player from another company costs money. Ctrl-C stops all sessions and removes their containers,
the kept ones too, and their tmux servers; kill -9 cannot.
"""
import argparse, glob, hashlib, json, os, random, re, shutil, signal, statistics, subprocess, sys, tempfile, threading, time
from concurrent.futures import ThreadPoolExecutor

import hands, openrouter, replay

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = f"{HERE}/out/play"
MODEL = "claude-sonnet-5-5"
STOP = threading.Event()  # Set by Ctrl-C and the like: every session winds down.

class Stopped(Exception): pass

def rest(seconds):
    if STOP.wait(max(0, seconds)): raise Stopped

def environment(extra=()):
    env = dict(os.environ)
    # With a key in the environment, `claude` itself would bill the API.
    for name in [n for n in env if n.startswith(("ANTHROPIC_", "GIANTS_DRINK_"))]: del env[name]
    env.update(pair.split("=", 1) for pair in extra)
    env["PATH"] = os.path.expanduser("~/.local/bin") + ":" + env.get("PATH", "")
    env["GIANTS_DRINK_BACKEND"] = "claude"  # Last, so that --env cannot turn it into the paid one.
    return env

def ask(system, text, effort="low", timeout=120, model=MODEL):
    """One question to the model. Raises RuntimeError when there is no answer to be had."""
    if "/" in model: return openrouter.ask(system, text, model, effort, timeout)
    run = subprocess.Popen(
        ["claude", "-p", "--output-format", "json", "--system-prompt", system, "--model", model, "--effort", effort,
         "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--no-session-persistence"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=environment(), cwd=tempfile.gettempdir())
    began, given = time.time(), text
    try:
        while True:
            try: out, _ = run.communicate(given, timeout=0.5); break
            except subprocess.TimeoutExpired: given = None
            if STOP.is_set(): raise Stopped
            if time.time() - began > timeout: raise RuntimeError("the model took too long")
    finally:
        if run.poll() is None: run.kill(); run.wait()
    try: answer = json.loads(out)
    except ValueError: raise RuntimeError("no answer from claude: " + out[:200])
    # Some versions print every message of the exchange, the result last.
    if isinstance(answer, list): answer = next((m for m in reversed(answer) if m.get("type") == "result"), {"is_error": True})
    if answer.get("is_error"): raise RuntimeError(str(answer.get("result"))[:200])
    return answer.get("result") or ""

def ask_json(system, text, **how):
    for attempt in range(3):
        try:
            answer = ask(system, text, **how)
            # The first object counts: a player sometimes thinks again after it, and writes another.
            return json.JSONDecoder().raw_decode(answer, max(answer.find("{"), 0))[0]
        except ValueError: problem = "an answer that is not JSON: " + answer[:200]
        except openrouter.Refused: raise
        except RuntimeError as error: problem = str(error); rest(5 * (attempt + 1))
    raise RuntimeError(problem)

# ---- The screen as a person sees it ---------------------------------------------------------

BLOCKS = re.compile(r"[\u2580-\u259f]")
KEYS = {"enter": "Enter", "return": "Enter", "tab": "Tab", "escape": "Escape", "esc": "Escape", "backspace": "BSpace", "delete": "DC",
        "space": "Space", "up": "Up", "down": "Down", "left": "Left", "right": "Right", "home": "Home", "end": "End",
        "pageup": "PPage", "pagedown": "NPage"}

def readable(raw):
    """The captured screen as text. Two things only colour shows are put into words: Jane's
    suggestion is faint text that is not typed yet, and the picture is a face, not characters."""
    rows, pixels = [], 0
    for row in raw.split("\n"):
        text, faint, italic, grey = "", False, False, False
        for part in re.split(r"(\x1b\[[\d;]*m)", row):
            if part.startswith("\x1b["):
                codes = part[2:-1].split(";")
                if codes in ([""], ["0"]): italic = grey = False
                if "3" in codes[:1]: italic = True
                if "23" in codes: italic = False
                if codes[-3:] == ["38", "5", "244"]: grey = True
                elif "39" in codes or "38" in codes: grey = False
            elif part:
                if (italic and grey) != faint:
                    faint = not faint
                    text += "[faint: " if faint else "]"
                text += part
        # The picture can pass in front of the faint text; that does not make it two.
        rows.append(re.sub(r"\]([\u2580-\u259f]*)\[faint: ", r"\1", text + ("]" if faint else "")))
    for k, row in enumerate(rows):
        # The bubble keeps its edges (▎ … ▌), so her words stand apart from the shell's.
        bubble = re.search(r"\u258e(.*?)\s*\u258c", row)
        pixels += len(BLOCKS.findall(row[:bubble.start()] if bubble else row))
        if bubble: row = row[:bubble.start()] + "\0" + bubble.group(1) + "\1" + row[bubble.end():]
        rows[k] = BLOCKS.sub(" ", row).replace("\0", "| ").replace("\1", " |").rstrip()
    text = re.sub(r"\n{3,}", "\n\n", "\n".join(rows)).strip("\n")
    said = any(re.search(r"\| .+ \|$", row) for row in rows)
    note = ""
    if pixels > 30: note = "On the right, drawn in glowing pixels: a small face" + (", with a speech bubble." if said else ".")
    elif pixels: note = "In a corner of the screen: a small flickering light."
    return text, note

def words(text):
    return set(re.findall(r"[^\s|\u2580-\u259f]+", text))

# ---- One session ------------------------------------------------------------------------------

def remove_kept(runs):
    """Removes the machine that the sessions of this runs folder kept, and one put aside there."""
    for path in glob.glob(f"{runs}/machine.json*"):
        try: found = re.search(r'"container":\s*"(giants-drink-kept-[\d-]+)"', open(path, encoding="utf-8").read())
        except OSError: continue
        if found: subprocess.run(["docker", "rm", "-f", found.group(1)], capture_output=True)

def persona(name):
    """players/NAME.txt: how their hands work (see hands.py) and how long they pause, then who they are."""
    head, text = open(f"{HERE}/players/{name}.txt", encoding="utf-8").read().split("\n\n", 1)
    def value(part):
        if re.fullmatch(r"[\d.]+-[\d.]+", part): return [float(n) for n in part.split("-")]
        return float(part) if re.fullmatch(r"[\d.]+", part) else part
    how = {key: [value(part) for part in rest.split()] for key, rest in (line.split(":", 1) for line in head.splitlines())}
    return how, text.strip()

def who(name):
    """The hands and the person: one of players/, or a fuller one of lives/, which borrows the hands of a short one."""
    path = f"{HERE}/lives/{name}.txt"
    if not os.path.exists(path): return persona(name)
    head, text = open(path, encoding="utf-8").read().split("\n\n", 1)
    return persona(head.split(":")[1].strip())[0], text.strip()

class Session:
    """The game in a tmux server of its own, and the player at its keyboard."""
    def __init__(self, folder, binary, name, visit, options):
        self.folder, self.binary, self.name, self.visit, self.options = folder, binary, name, visit, options
        self.runs = os.path.join(os.path.dirname(folder), "runs")
        self.how, self.person = who(name)
        self.hands = None
        self.socket = f"gd-play-{os.getpid()}-{os.path.basename(os.path.dirname(folder))}-{visit}-{random.randrange(16**6):06x}"
        self.pid, self.run, self.zero = None, None, None
        self.steps, self.stuck_since, self.typed = [], None, 0
        self.last_key = time.time()
        os.makedirs(folder); os.makedirs(self.runs, exist_ok=True)

    def tmux(self, *args, **more):
        return subprocess.run(["tmux", "-L", self.socket, *args], capture_output=True, text=True, **more)

    def screen(self):
        return readable(self.tmux("capture-pane", "-p", "-e").stdout)

    def over(self):
        """Has the game ended by itself?"""
        return self.tmux("display-message", "-p", "#{pane_dead}").stdout.strip() != "0"

    def open(self):
        # The next run's scene is written in the background. When there is no next visit that is
        # a long model call for nothing, and it is skipped by filling both places in the queue
        # with folders, which the game counts but cannot read.
        if self.visit == self.options.visits and not glob.glob(self.runs + "/scenes/*.json"):
            for k in (1, 2): os.makedirs(f"{self.runs}/scenes/none-{k}.json", exist_ok=True)
        if self.visit == 1:
            if self.options.scene:
                os.makedirs(f"{self.runs}/scenes", exist_ok=True)
                shutil.copy(self.options.scene, f"{self.runs}/scenes/00-seed.json")  # Taken first.
            if self.options.page: shutil.copy(self.options.page, f"{self.runs}/player.md")
        config = os.path.join(self.folder, "tmux.conf")
        # remain-on-exit keeps the last words of a game that fails to start.
        with open(config, "w") as file:
            file.write("set -g status off\nset -g remain-on-exit on\nset -s escape-time 0\nset -g default-terminal tmux-256color\n")
        before = set(os.listdir(self.runs))
        env = environment(self.options.env) | {"GIANTS_DRINK_RUNS": self.runs}
        cols, rows = self.options.size.split("x")
        began = self.tmux("-f", config, "new-session", "-d", "-x", cols, "-y", rows, "-c", self.folder, self.binary, env=env)
        if began.returncode: raise RuntimeError("tmux: " + began.stderr.strip())
        self.pid = int(self.tmux("display-message", "-p", "#{pane_pid}").stdout)
        while True:
            rest(1)
            new = [d for d in set(os.listdir(self.runs)) - before if os.path.exists(f"{self.runs}/{d}/events.jsonl")]
            if new:
                self.run = f"{self.runs}/{new[0]}"
                # The recording's clock starts as meta.json is written.
                self.zero = os.stat(self.run + "/meta.json").st_mtime
                self.hands = hands.Hands(self.how, self.press, rest, hands.CommandLine(self.run))
                if any(e["type"] == "prompt_status" for e in replay.read_events(self.run)): return
            if self.over(): raise RuntimeError("the game ended at once: " + self.tmux("capture-pane", "-p").stdout.strip()[-300:])
            if time.time() - self.last_key > 300: raise RuntimeError("no prompt after 5 minutes")

    def close(self):
        """Leaves nothing behind, whatever state the session is in."""
        if self.pid:
            self.tmux("send-keys", "F12")
            for _ in range(40):
                if self.over(): break
                time.sleep(0.25)
        socket = self.tmux("display-message", "-p", "#{socket_path}").stdout.strip()
        self.tmux("kill-server")
        if self.socket in socket and os.path.exists(socket): os.unlink(socket)  # tmux leaves it.
        if self.pid:
            # Told by the hangup, the game puts its machine in order. Nothing may be removed
            # under it before it has gone, or it could still make another.
            for _ in range(40):
                if not os.path.exists(f"/proc/{self.pid}"): break
                time.sleep(0.25)
            else:
                try: os.kill(self.pid, signal.SIGKILL)
                except ProcessLookupError: pass
            # The game removes its own containers; these are for when it could not. The one it
            # keeps is for the next visit, and is removed after the last (`remove_kept`).
            for name in (f"giants-drink-{self.pid}", f"giants-drink-scratch-{self.pid}"):
                subprocess.run(["docker", "rm", "-f", name], capture_output=True)

    # -- Hands

    def press(self, key):
        """One key, by its tmux name, or one character."""
        # tmux takes a lone `;` for the end of its own command.
        self.tmux("send-keys", *(["-l", "--", "\\;" if key == ";" else key] if len(key) == 1 else [key]))
        self.last_key = time.time()

    def act(self, move):
        """Types what the player decided on. Returns what was done, as the player would tell it."""
        did = []
        text = move.get("type")
        if isinstance(text, str) and text:
            self.hands.seen = "\n".join(step["screen"] for step in self.steps[-6:])
            self.hands.type(text)
            did.append(f"typed `{text}`")
        keys = move.get("keys") or []
        for key in [keys] if isinstance(keys, str) else keys:
            key = str(key)
            control = re.fullmatch(r"(?:ctrl|control|c)[-+ ]?([a-z\\])|\^([a-z\\])", key, re.I) if len(key) > 1 else None
            name = "C-" + (control.group(1) or control.group(2)).lower() if control else key if len(key) == 1 else KEYS.get(re.sub(r"[ _-]", "", key.lower()))
            if not name: did.append(f"(no such key: {key})"); continue
            self.hands.wait(random.uniform(1.5, 5))
            self.press(name)
            did.append(key)
        self.typed += bool(text) and "Enter" in did
        return " ".join(did) if did else "did nothing"

    # -- Eyes and patience

    def watch(self, seconds, seen):
        """Sits still for so long, or until there are new words on the screen."""
        until = time.time() + seconds
        while time.time() < until:
            rest(min(0.5, max(0.05, until - time.time())))
            if words(self.screen()[0]) - seen: return True
            if self.over(): return True
        return False

    def steady(self):
        """Waits until the screen has stopped changing: output still coming, or Jane's words,
        which appear letter by letter. Returns the words on it."""
        last = None
        for _ in range(20):
            now = words(self.screen()[0])
            if now == last: break
            last = now
            rest(0.5)
        return now

    def settle(self):
        """Waits for output to stop, then takes as long as reading what is new would."""
        seen = words("" if not self.steps else self.steps[-1]["screen"])
        rest(0.5)
        now = self.steady()
        low, high = self.how["pause"][0]
        self.watch(min(12, len(now - seen) / 5) + random.uniform(low, high), now)
        # Now and then a person looks away or thinks for a good while, more so when stuck. Jane
        # is woken by that (GIANTS_DRINK_STALL_SHORT, _LONG), and what she does ends it.
        chance, (low, high) = self.how["long"]
        if self.steps and random.random() < chance * (3 if self.stuck_since else 1):
            self.watch(random.uniform(low, high), words(self.screen()[0]))

    def decide(self, begun, memory):
        """Asks the player for a move. If the screen says something new while they were making up
        their mind (it is usually Jane), they look again, once."""
        for look in range(2):
            self.steady()
            screen, picture = self.screen()
            now = time.time()
            lines = [f"They have been at it for {max(1, round((now - begun) / 60))} min."]
            if self.stuck_since: lines[0] += f" They have felt stuck for {max(1, round((now - self.stuck_since) / 60))} min."
            if now - self.last_key > 20: lines[0] += f" They last pressed a key {round(now - self.last_key)} s ago."
            if memory: lines.append("They have played it before. What they remember:\n" + memory)
            if self.steps:
                lines.append("What they did so far and what they thought, oldest first:\n" + "\n".join(
                    f"- {replay.clock(s['at'] - begun)} {s['did']} ({s['thought']})" for s in self.steps[-15:]))
            lines.append(f"Their screen now:\n-----\n{screen}\n-----" + (f"\n{picture}" if picture else ""))
            move = ask_json(open(f"{HERE}/prompts/player.txt").read().replace("{PERSON}", self.person), "\n\n".join(lines), model=self.options.player)
            if self.over() or not words(self.screen()[0]) - words(screen): break
        return screen, move, look, round(time.time() - now, 1)

    def play(self, memory):
        """Plays until the player leaves or a limit is reached. Returns how and why it ended."""
        begun, options = time.time(), self.options
        log = open(f"{self.folder}/player.jsonl", "w", encoding="utf-8")
        while True:
            if self.over(): return "left (closed the shell)", self.steps[-1]["thought"] if self.steps else ""
            if time.time() - begun > options.minutes * 60: return "limit", f"{options.minutes:g} minutes"
            if self.typed >= options.commands: return "limit", f"{options.commands} commands"
            self.settle()
            if self.over(): continue
            screen, move, looks, took = self.decide(begun, memory)
            if self.over(): continue
            stuck = bool(move.get("stuck"))
            self.stuck_since = (self.stuck_since or time.time()) if stuck else None
            interest = move.get("interest")
            step = {"t": round(time.time() - self.zero, 1), "at": time.time(), "thought": str(move.get("thought", "")), "stuck": stuck,
                    "interest": min(5, max(1, round(interest))) if isinstance(interest, (int, float)) else None,
                    "screen": screen, "move": move, "looked_again": looks, "took": took, "did": ""}
            self.steps.append(step)
            try:
                if "quit" in move: step["did"] = "closed the program"; return "left", str(move["quit"])
                if move.get("wait") and not move.get("type") and not move.get("keys"):
                    seconds = min(120, max(1, float(move["wait"])))
                    step["did"] = f"waited {seconds:g} s"
                    self.watch(seconds, words(screen))
                else: step["did"] = self.act(move)
            finally:
                log.write(json.dumps(step, ensure_ascii=False) + "\n"); log.flush()

    def go(self, memory=""):
        began, how, why = time.time(), "failed", ""
        try:
            self.open()
            how, why = self.play(memory)
        except Stopped: how = "interrupted"
        except openrouter.OverLimit as error: how, why = "limit", str(error)
        except Exception as error: why = f"{type(error).__name__}: {error}"
        finally: self.close()
        result = {"persona": self.name, "player": self.options.player, "visit": self.visit, "run": os.path.relpath(self.run, self.folder) if self.run else None,
                  "end": how, "why": why, "began": round(began), "steps": len(self.steps)}
        with open(f"{self.folder}/session.json", "w") as file: json.dump(result, file, indent=1, ensure_ascii=False)
        if how not in ("failed", "interrupted") and self.steps:
            try: self.review()
            except (RuntimeError, openrouter.OverLimit, Stopped) as error: print(f"{os.path.relpath(self.folder, OUT)}: no review: {error}", flush=True)
        return result

    def review(self):
        """What the player, looking back, says of it. A quote that is not from the session is asked for again, once."""
        played = replay.replay(self.run)
        text = "\n".join(line for _, _, line in replay.seen(played, steps=self.steps))
        moments = places("\n".join(line for _, _, line in replay.seen(played)))
        system, ask_for = open(f"{HERE}/prompts/review.txt").read().replace("{PERSON}", self.person), text
        for attempt in range(2):
            said = ask_json(system, ask_for, effort="medium", timeout=300, model=self.options.player)
            wrong = []
            for key in ("liked", "wished_away"):
                part = said[key] = said.get(key) if isinstance(said.get(key), dict) else {}
                part["at"] = place(part.get("quote") or "", moments)
                if part.get("quote") and not part["at"]: wrong.append(part["quote"])
            if not wrong: break
            ask_for = text + "\n\nThese lines are not on the screen above; copy others, exactly:\n" + "\n".join(wrong)
        with open(f"{self.folder}/review.json", "w") as file: json.dump(said, file, indent=1, ensure_ascii=False)

def money(options):
    """Sets the limit for a player that costs money, and says what this can come to."""
    if "/" not in options.player: return
    if options.limit is None: sys.exit(f"{options.player} costs money: give the most this may spend, as --limit DOLLARS")
    sessions = len(options.persona.split(",")) * options.runs * options.visits
    try:
        openrouter.the_key()
        openrouter.PURSE = openrouter.Purse(options.limit)
        # At most 7 questions a minute were seen, and 16 kB a question; the review reads all of a session.
        moves, review = 8 * options.minutes, "x" * 60000
        top = sessions * (moves * openrouter.most(options.player, "x" * 16000) + openrouter.most(options.player, review))
        usual = sessions * (4 * options.minutes * openrouter.likely(options.player, 12000, 300) + openrouter.likely(options.player, 20000, 1000))
        over = openrouter.overshoot(options.player)
        openrouter.afford(min(usual, options.limit))
    except (RuntimeError, openrouter.OverLimit) as error: sys.exit(str(error))
    print(f"{options.player} plays {sessions} sessions: at most about ${top:.2f}, probably about ${usual:.2f}; stops at the limit of ${options.limit:.2f}"
          f" (a call whose answer nothing held back could add ${over:.2f})", flush=True)

def play_label(options):
    names = options.persona.split(",")
    for name in names: who(name)  # A misspelt name is told now, not after the first session.
    os.makedirs(f"{OUT}/{options.label}", exist_ok=True)
    # A label stands for one build. It is copied, so that a rebuild during the runs changes nothing.
    built = hashlib.sha256(open(options.bin, "rb").read()).hexdigest()[:16]
    what = {"sha256": built, "env": sorted(options.env), "size": options.size}
    for name in ("scene", "page"):
        if getattr(options, name): what[name] = hashlib.sha256(open(getattr(options, name), "rb").read()).hexdigest()[:16]
    about, binary = f"{OUT}/{options.label}/label.json", f"{OUT}/{options.label}/giants-drink"
    if os.path.exists(about):
        was = json.load(open(about))
        if {k: was.get(k) for k in what | {"scene": 0, "page": 0}} != {"scene": None, "page": None} | what: sys.exit(f"{options.label} was played with another build, --env, --size, --scene or --page ({about}). Pick another label.")
    else:
        shutil.copy2(options.bin, binary)
        with open(about, "w") as file: json.dump(what | {"bin": os.path.abspath(options.bin)}, file, indent=1)
    jobs = []
    for name in names:
        taken = [int(d.rsplit("-", 1)[1]) for d in glob.glob(f"{OUT}/{options.label}/{name}-[0-9]*")]
        for k in range(options.runs):
            folder = f"{OUT}/{options.label}/{name}-{max(taken, default=0) + k + 1:02d}"
            os.makedirs(folder)
            jobs.append((name, folder))
    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP): signal.signal(number, lambda *_: STOP.set())

    def one(job):
        (name, folder), k = job
        # Not all at once: each start is several model calls and a container.
        STOP.wait(4 * (k % options.jobs))
        memory = ""
        try:
            for visit in range(1, options.visits + 1):
                if STOP.is_set() or (openrouter.PURSE and openrouter.PURSE.empty): return
                session = Session(f"{folder}/v{visit}", binary, name, visit, options)
                print(f"{os.path.relpath(session.folder, OUT)}: started (tmux -L {session.socket} attach -r)", flush=True)
                end = session.go(memory)
                print(f"{os.path.relpath(session.folder, OUT)}: {end['end']}: {end['why']}", flush=True)
                if end["end"] in ("failed", "interrupted"): return
                memory = "\n".join(f"- {s['did']} ({s['thought']})" for s in session.steps[-6:]) + f"\n- They stopped: {end['why']}"
        finally: remove_kept(f"{folder}/runs")
    with ThreadPoolExecutor(options.jobs) as pool: list(pool.map(one, [(job, k) for k, job in enumerate(jobs)]))

# ---- Reading sessions back --------------------------------------------------------------------

def load(folder, label=None):
    """A session as {id, label, end, why, steps, play, n}, from a session's folder or a bare run folder."""
    folder = os.path.abspath(folder)
    session = {"id": os.path.relpath(folder, OUT) if folder.startswith(OUT + "/") else os.path.basename(folder),
               "end": "", "why": "", "steps": [], "persona": "", "visit": 1}
    run = folder
    if os.path.exists(f"{folder}/session.json"):
        session |= json.load(open(f"{folder}/session.json"))
        if not session["run"]: return session | {"label": label, "play": None}
        run = f"{folder}/{session['run']}"
        if os.path.exists(f"{folder}/player.jsonl"):
            session["steps"] = [json.loads(line) for line in open(f"{folder}/player.jsonl", encoding="utf-8")]
    if os.path.exists(f"{folder}/review.json"): session["review"] = json.load(open(f"{folder}/review.json"))
    play = replay.replay(run)
    if not session["end"]: session["end"] = play["end_reason"] or "the recording stops"
    verdicts = f"{OUT}/judged/{session['id'].replace('/', '_')}.json"
    session["verdicts"] = json.load(open(verdicts)) if os.path.exists(verdicts) else []
    return session | {"label": label or session["id"], "play": play, "n": replay.numbers(play)}

def sessions(labels):
    """All sessions of the labels, those that did not get to be played left out but told."""
    found = {}
    for label in labels.split(","):
        if os.path.exists(f"{label}/events.jsonl"): found[os.path.basename(os.path.abspath(label))] = [load(label)]; continue
        folders = sorted(os.path.dirname(f) for f in glob.glob(f"{OUT}/{label}/*/v*/session.json"))
        if not folders: sys.exit(f"no finished sessions under {OUT}/{label}")
        rows = [load(folder, label) for folder in folders]
        for row in rows:
            if row["end"] in ("failed", "interrupted") or not row["play"]: print(f"left out: {row['id']} {row['end']}: {row['why']}")
        found[label] = [row for row in rows if row["end"] not in ("failed", "interrupted") and row["play"]]
    return found

def mean(values): return sum(values) / len(values) if values else None

def spread(values, form="{:.1f}"):
    """The average, and the lowest and highest when there is more than one."""
    values = [v for v in values if v is not None]
    if not values: return "-"
    if len(values) == 1: return form.format(values[0])
    return f"{form.format(mean(values))} [{form.format(min(values))}..{form.format(max(values))}]"

def verdict(session, key):
    return mean([v[key] for v in session["verdicts"] if isinstance(v.get(key), (int, float))])

def report(labels):
    found = sessions(labels)
    rows, n = [], lambda key: lambda s: s["n"][key]
    def row(title, value, form="{:.1f}"): rows.append((title, [spread([value(s) for s in group], form) for group in found.values()]))
    def total(title, value): rows.append((title, [value([s["n"] for s in group]) for group in found.values()]))
    ratio = lambda a, b: a / b if b else None
    interest = lambda s: [step["interest"] for step in s["steps"] if step.get("interest")]
    third = lambda s, k: mean(interest(s)[len(interest(s)) * k // 3:len(interest(s)) * (k + 1) // 3])
    # What an older build does not mark, the judge estimates; "~" says so.
    guess = lambda key, judged: lambda s: s["n"][key] if s["n"]["marked"] else verdict(s, judged)
    marks = lambda group: "" if all(s["n"]["marked"] for s in group) else "~"

    row("minutes", n("minutes")); row("commands", n("commands"), "{:.0f}")
    row("wait for the first prompt, s", n("start_wait"), "{:.0f}")
    for title, key, judged in (("challenges started", "started", "begun"), ("  solved", "solved", "finished")):
        rows.append((title, [(marks(group) + spread([guess(key, judged)(s) for s in group])).replace("~-", "-") for group in found.values()]))
    for key in ("helped", "dropped"):
        rows.append(("  " + {"helped": "solved with help"}.get(key, key), [spread([s["n"][key] if s["n"]["marked"] else None for s in group]) for group in found.values()]))
    row("suggestions shown", n("shown")); row("  taken with Tab", n("accepted")); row("  typed out by hand", n("by_hand"))
    row("Jane spoke, times per command", lambda s: ratio(s["n"]["says"], s["n"]["commands"]), "{:.2f}")
    total("  after: Enter / command end / stall / design", lambda ns: " / ".join(str(sum(x["says_by"][k] for x in ns)) for k in ("enter", "finished", "stall", "design")))
    total("  stalls, and those she spoke at", lambda ns: f"{sum(x['stalls'] for x in ns)}, {sum(x['stalls_spoken'] for x in ns)}")
    waits = lambda ns: [w for x in ns for w in x["waits"]]
    total("Enter to her first word, s: median", lambda ns: f"{statistics.median(waits(ns)):.1f} (longest {max(waits(ns)):.0f}, n {len(waits(ns))})" if waits(ns) else "-")
    total("spoken to: lines, of them questions", lambda ns: f"{sum(x['said'] + x['asked'] for x in ns)}, {sum(x['asked'] for x in ns)}")
    total("  answered in that turn", lambda ns: f"{sum(x['answered'] for x in ns)} of {sum(x['heard'] for x in ns)}")
    total("errors / notices to the player", lambda ns: f"{sum(x['errors'] for x in ns)} / {sum(x['notices'] for x in ns)}")
    total("designs / handovers / remembered", lambda ns: " / ".join(str(sum(x[k] for x in ns)) for k in ("designs", "handovers", "remembered")))
    row("interest (1-5), whole session", lambda s: mean(interest(s)))
    for k, title in enumerate(("  first third", "  middle third", "  last third")): row(title, lambda s, k=k: third(s, k))
    row("stuck, share of moves", lambda s: ratio(sum(step["stuck"] for step in s["steps"]), len(s["steps"])), "{:.0%}")
    rows.append(("left by choice", [f"{sum(s['end'].startswith('left') for s in group)} of {len(group)}" for group in found.values()]))
    reviews = lambda group: [s["review"] for s in group if s.get("review")]
    rows.append(("would open it again tomorrow", [f"{sum(r.get('again') is True for r in reviews(group))} of {len(reviews(group))}" if reviews(group) else "-" for group in found.values()]))
    for key in ("build", "find", "help", "keep"): row(f"judge: {key}", lambda s: verdict(s, key))
    row("judge: answers given away", lambda s: verdict(s, "gave"))

    width = max(26, *(len(cell) + 2 for _, cells in rows for cell in cells))
    print(f"\n{'':36}" + "".join(f"{f'{label} ({len(group)})':<{width}}" for label, group in found.items()))
    for title, cells in rows: print(f"{title:36}" + "".join(f"{cell:<{width}}" for cell in cells).rstrip())
    print("average [lowest..highest] over the sessions; ~ the judge's estimate, as this build marks no challenges (- not judged)\n")
    for group in found.values():
        for s in group:
            x = s["n"]
            told = "/".join(str(x[k]) for k in ("started", "solved", "helped", "dropped")) if x["marked"] else \
                "~" + "/".join("?" if verdict(s, k) is None else f"{verdict(s, k):.1f}" for k in ("begun", "finished"))
            print(f"{s['id']}: {x['minutes']:.1f} min, {x['commands']} cmd, challenges {told}, suggestions {x['accepted']}/{x['shown']}, "
                  f"spoke {x['says']}, interest {''.join(str(i) for i in interest(s)) or '-'}, {s['end']}" + (f": {s['why']}" if s["why"] else ""))
            if s.get("review"): print(review_text(s["review"]))
            for line in x["unanswered"]: print(f"    no answer to: {line}")
            for line in x["trouble"]: print(f"    trouble: {line}")
            for line in sorted(set(x["reasons"])): print(f"    suggested because: {line}")

# ---- The judge --------------------------------------------------------------------------------

def review_text(review):
    """A player's review, for reading."""
    quote = lambda part: "nothing" if not part.get("quote") else (f"[{part['at']}] " if part.get("at") else "(not in the session) ") + f"{part['quote']}\n              {part.get('why', '')}"
    return (f"  To a friend: {review.get('friend', '')}\n  Liked most: {quote(review['liked'])}\n  Wished away: {quote(review['wished_away'])}\n"
            f"  Again tomorrow: {'yes' if review.get('again') is True else 'no'}. {review.get('why', '')}")

def for_judging(session):
    """The transcript a judge reads: nothing private and nothing that names the build, cut to a
    size that leaves the judge attentive. Longer sessions lose output, not events."""
    for lines in (9, 6, 4, 2):
        text = replay.transcript(session["play"], lines=lines, width=140, private=False)
        if len(text) < 24000: break
    return text

def places(text):
    """The transcript's moments, for finding what a judge quotes: (time, words) of each."""
    return [(m.group(1), flat(m.group(2))) for m in re.finditer(r"^\[(\d+:\d\d)\] (.*(?:\n(?!\[\d+:).*)*)", text, re.M)]

def flat(text):
    return re.sub(r"[\W_]+", " ", text).strip().lower()

def place(quote, moments, hers=False):
    """The time of the moment a quote is from, or None: a quote that is not in the transcript is
    marked, so that nobody builds on it. Judges leave out the start of a line and its time.
    `hers` looks only at what Jane said, where the player may have typed the same."""
    m = re.match(r"\s*(?:\[(\d+:\d\d)\])?\s*(?:JANE(?: SUGGESTS| \([^)]*\))?:|\$)?\s*(.*)", str(quote), re.S)
    time, said = m.group(1), flat(m.group(2))
    where = [t for t, words in moments if said and f" {said} " in f" {words} " and (words.startswith("jane") or not (hers or "JANE" in str(quote)))]
    return (time if time in where else where[0]) if where else None

def judge(labels, reps):
    everyone = [s for group in sessions(labels).values() for s in group if s["n"]["commands"]]
    system = open(f"{HERE}/prompts/playjudge.txt").read()
    jobs = []
    for rep in range(reps):
        # A few to a sheet, labels mixed, so that scores are given in comparison; and in another
        # order each time, so that no session always comes first.
        order = everyone[:]; random.shuffle(order)
        jobs += [order[k:k + 3] for k in range(0, len(order), 3)]
    def one(sheet):
        ids = {f"P{k + 1}": s for k, s in enumerate(sheet)}
        body = "\n\n".join(f"## {i}\n{for_judging(s)}\n[the recording ends here]" for i, s in ids.items())
        try: given = ask_json(system, body, effort="medium", timeout=400).get("sessions", {})
        except RuntimeError as error: print("judge error:", error); return []
        return [(s, given[i]) for i, s in ids.items() if isinstance(given.get(i), dict)]
    fresh = {}
    with ThreadPoolExecutor(4) as pool:
        for s, said in (pair for sheet in pool.map(one, jobs) for pair in sheet):
            moments = places(for_judging(s))
            def check(quote, hers=False):
                time = place(quote, moments, hers)
                return f"[{time}] " + re.sub(r"^\s*\[\d+:\d\d\]\s*", "", str(quote)) if time else f"(not in the transcript) {quote}"
            # One place counts once, though a suggestion and its comment may both be quoted.
            said["given_away"] = list({q.split("]")[0]: q for q in (check(q, True) for q in said.get("given_away") or [])}.values())
            said["gave"] = sum(not q.startswith("(not in") for q in said["given_away"])
            for key in ("best", "worst"): said[key] = check(said.get(key, ""))
            fresh.setdefault(s["id"], (s, []))[1].append(said)
    os.makedirs(f"{OUT}/judged", exist_ok=True)
    for name, (s, said) in fresh.items():
        s["verdicts"] = said
        with open(f"{OUT}/judged/{name.replace('/', '_')}.json", "w") as file: json.dump(said, file, indent=1, ensure_ascii=False)
    for s in everyone:
        if s["id"] not in fresh: print(f"\n{s['id']}: not judged"); continue
        print(f"\n{s['id']}: " + ", ".join(f"{k} {verdict(s, k):.1f}" for k in ("build", "find", "help", "keep"))
              + f", challenges begun ~{verdict(s, 'begun'):.1f}, finished ~{verdict(s, 'finished'):.1f}")
        for said in s["verdicts"]: print(f"  {said.get('why', '')}\n    best:  {said['best']}\n    worst: {said['worst']}")
        # How many of the judges named each place says how sure it is.
        named = {}
        for said in s["verdicts"]:
            for quote in said["given_away"]: named.setdefault(quote.split("]")[0], []).append(quote)
        for key in sorted(named, key=lambda k: [int(n) for n in re.findall(r"\d+", k)] if k[0] == "[" else [10**6]):
            print(f"    given away ({len(named[key])} of {len(s['verdicts'])}): {max(named[key], key=len)}")
    report(labels)

def show(name, public):
    folder = next((f for f in (name, f"{OUT}/{name}", f"{OUT}/{name}/v1") if os.path.exists(f"{f}/events.jsonl") or os.path.exists(f"{f}/session.json")), None)
    if not folder: sys.exit(f"no such session: {name}")
    s = load(folder)
    if not s["play"]: sys.exit(f"{s['id']} was not played: {s['end']}: {s['why']}")
    print(for_judging(s) if public else replay.transcript(s["play"], steps=s["steps"]))
    if not public and s["why"]: print(f"The player {s['end']}: {s['why']}")
    if not public and s.get("review"): print(review_text(s["review"]))

def recordings(what):
    """Every run folder under a label, a persona of a label, a folder or a pattern of folders."""
    for pattern in (os.path.expanduser(what), f"{OUT}/{what}", f"{OUT}/{what}-[0-9]*"):
        found = {os.path.realpath(os.path.dirname(f)) for top in glob.glob(pattern) for f in glob.glob(f"{top}/**/events.jsonl", recursive=True)}
        if found: return sorted(found)
    sys.exit(f"no recordings in {what}")

def hands_table(things):
    columns = []
    for what in things:
        runs = recordings(what)
        # A run with hardly a key in it was opened and closed, not played.
        played = [run for run in runs if replay.typing(run)["keys"] >= 30]
        if len(played) < len(runs): print(f"{what}: {len(runs) - len(played)} of {len(runs)} recordings left out, with fewer than 30 keys at the prompt")
        if played: columns.append(("/".join(what.rstrip("/").split("/")[-2:])[-22:], replay.hands(played)))
    if not columns: return
    print(f"\n{'':34}" + "".join(f"{title:<24}" for title, _ in columns).rstrip())
    for k, (title, _) in enumerate(columns[0][1]): print(f"{title:34}" + "".join(f"{rows[k][1]:<24}" for _, rows in columns).rstrip())

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("run")
    p.add_argument("--bin", required=True); p.add_argument("--label", required=True)
    p.add_argument("--persona", default="engineer,beginner"); p.add_argument("--runs", type=int, default=1)
    p.add_argument("--visits", type=int, default=1); p.add_argument("--env", action="append", default=[], metavar="K=V")
    p.add_argument("--minutes", type=float, default=15); p.add_argument("--commands", type=int, default=60)
    p.add_argument("--jobs", type=int, default=4); p.add_argument("--size", default="120x36")
    p.add_argument("--scene"); p.add_argument("--page")
    p.add_argument("--player", default=MODEL, metavar="MODEL", help="who plays: a model of the claude tool, or company/model on OpenRouter")
    p.add_argument("--limit", type=openrouter.dollars, metavar="DOLLARS", help="the most that a player on OpenRouter may spend. " + openrouter.LIMITS)
    for name in ("report", "judge"): commands.add_parser(name).add_argument("labels")
    commands.choices["judge"].add_argument("--reps", type=int, default=2)
    commands.add_parser("hands").add_argument("what", nargs="+")
    p = commands.add_parser("show"); p.add_argument("session"); p.add_argument("--public", action="store_true", help="as a judge sees it")
    options = parser.parse_args()
    if options.command == "run":
        if not re.fullmatch(r"[\w.-]+", options.label) or options.label == "judged": sys.exit("a label is letters, digits, - and _")
        if any("=" not in pair for pair in options.env): sys.exit("--env takes K=V")
        money(options)
        play_label(options)
        if openrouter.PURSE: print(openrouter.PURSE.told())
    elif options.command == "report": report(options.labels)
    elif options.command == "judge": judge(options.labels, options.reps)
    elif options.command == "hands": hands_table(options.what)
    else: show(options.session, options.public)
