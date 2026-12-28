#!/usr/bin/env python3
"""Tests of the simulated players' hands and of what is counted about hands. No model, no game:
python3 tools/lab/test_hands.py"""
import fcntl, json, os, pty, random, re, select, signal, statistics, struct, subprocess, sys, tempfile, termios, threading, time, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from pathlib import Path
import hands, play, replay

LINES = ["ls -la /var/log", "grep -rn 'left the door' notes/ | sort | uniq -c", "cat aabbcc.txt", "x", "cd", "echo hello  there!!",
         "for f in *; do head -1 \"$f\"; done", "sudo kill -9 4312", "# who are you?"]
CALM = {"typing": [[50, 130]], "slips": [0, 0, 0]}

class Paper:
    """A line that takes the keys as a terminal would."""
    def __init__(self, **how):
        self.line, self.keys, self.time, self.gaps = "", [], 0, []
        self.hands = hands.Hands(CALM | how, self.press, self.rest)
    def press(self, key):
        self.keys.append(key); self.gaps.append(self.time); self.time = 0
        self.line = self.line[:-1] if key == "BSpace" else self.line + key
    def rest(self, seconds): self.time += seconds

def key(t, name, **more): return {"t": t, "type": "key", "name": name, "bytes": "", **more}

class Slips(unittest.TestCase):
    def setUp(self): random.seed(7)

    def test_what_is_noticed_is_put_right(self):
        slipped = 0
        for k in range(1500):
            paper = Paper(slips=[random.choice([0.03, 0.2, 0.5]), random.random(), 0])
            text = LINES[k % len(LINES)]
            paper.hands.type(text)
            self.assertEqual(paper.line, text)
            self.assertEqual(paper.hands.line, text)
            slipped += "BSpace" in paper.keys
        self.assertGreater(slipped, 500)

    def test_every_kind_of_slip_is_made(self):
        left = set()
        for _ in range(3000):
            paper = Paper(slips=[0.1, 0, 1])
            paper.hands.type("cat log")
            left.add(paper.line)
        for line, kind in {"cst log": "beside", "act log": "swapped", "catt log": "doubled", "ct log": "missed",
                           "catlog": "space missed", "catl og": "space late"}.items(): self.assertIn(line, left, kind)

    def test_some_are_seen_at_once_some_later_some_never(self):
        runs, wrong = [], 0
        for _ in range(400):
            paper = Paper(slips=[0.03, 0.45, 0.1])
            paper.hands.type(LINES[1])
            wrong += paper.line != LINES[1]
            runs += [len(run) for run in re.findall("b+", "".join("b" if k == "BSpace" else "." for k in paper.keys))]
        self.assertGreater(runs.count(1), len(runs) * 0.3)
        self.assertGreater(sum(run > 2 for run in runs), len(runs) * 0.25)
        self.assertTrue(10 < wrong < 120, wrong)

    def test_the_beat_is_uneven(self):
        paper = Paper()
        for _ in range(60): paper.hands.type(LINES[1])
        after = {True: [], False: []}
        for before, c, gap in zip(paper.keys, paper.keys[1:], paper.gaps[1:]):
            if c.isalnum() and (before == " " or before.isalnum()): after[before == " "].append(gap)
        self.assertGreater(statistics.mean(after[True]), 1.5 * statistics.mean(after[False]))   # Between words, and within.
        symbols = [gap for c, gap in zip(paper.keys, paper.gaps) if c in "'|-/"]
        self.assertGreater(statistics.mean(symbols), 1.5 * statistics.mean(after[False]))
        self.assertGreater(statistics.pstdev(paper.gaps) / statistics.mean(paper.gaps), 0.9)
        self.assertTrue(0.06 < statistics.median(after[False]) < 0.1)                           # The persona's own speed.

class Personas(unittest.TestCase):
    def test_every_persona_can_type(self):
        names = [f[:-4] for f in os.listdir(f"{play.HERE}/players")]
        self.assertIn("breaker", names)
        for name in names:
            how, person = play.persona(name)
            self.assertTrue(person)
            for habit, kinds in {"typing": [list], "slips": [float] * 3, "tab": [float], "recall": [float], "clear": [float, str],
                                 "pause": [list], "long": [float, list]}.items():
                self.assertEqual([type(part) for part in how[habit]], kinds, f"{name}: {habit}")
            self.assertIn(how["clear"][1], ("C-u", "C-c", "BSpace"))

class Shell:
    """A real bash in a folder of its own, recorded as the game records it (src/record.rs): with the
    prompt marks of world/Dockerfile, and written out when nothing has happened for half a second."""
    RC = """PS1='\\[\\e]133;A\\a\\]'"$BEFORE"'$ \\[\\e]133;B\\a\\]'; PS0='\\e]133;C\\a'; HISTCONTROL=ignoreboth; HISTFILE=
PROMPT_COMMAND='printf "\\e]133;D;%s\\a" "$?"; history 1 >> "$RAN"'
"""
    def __init__(self, folder, wide=120, prompt=""):
        self.run, self.ran = folder, f"{folder}/ran"
        home = f"{folder}/home"
        os.makedirs(f"{home}/harbour")
        for name in ("storyline.txt", "lanternA.txt", "lanternB.txt", "harbour/ledger.txt"): Path(home, name).touch()
        for name in ("rc", "ran", "screen.cast", "events.jsonl"): Path(folder, name).write_text({"rc": self.RC, "screen.cast": json.dumps({"version": 2, "width": wide}) + "\n"}.get(name, ""))
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(home)
            os.execvpe("bash", ["bash", "--noprofile", "--rcfile", f"{folder}/rc"], {"PATH": os.environ["PATH"], "TERM": "xterm-256color", "RAN": self.ran, "BEFORE": prompt, "INPUTRC": "/dev/null"})
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 36, wide, 0, 0))
        self.keys, self.held, self.lock = [], [], threading.Lock()
        self.thread = threading.Thread(target=self.record, daemon=True); self.thread.start()
        time.sleep(0.8)
    def record(self):
        text = ""
        while True:
            if select.select([self.fd], [], [], 0.5)[0]:
                try: data = os.read(self.fd, 65536).decode()
                except OSError: return
                text += data
                self.held.append(("screen.cast", [0, "o", data]))
                while "\x1b]133;C" in text:
                    line, _, text = text.partition("\x1b]133;C")
                    line = hands.on_line(line.rpartition("\x1b]133;B\x07")[2].split("\r\n")[0])
                    self.held.append(("events.jsonl", {"t": 0, "type": "command_start", "text": line}))
            else:
                with self.lock: rows, self.held = self.held, []
                for name, row in rows:
                    with open(f"{self.run}/{name}", "a") as file: file.write(json.dumps(row) + "\n")
    def press(self, key):
        self.keys.append(key)
        with self.lock: self.held.append(("events.jsonl", {"t": 0, "type": "key", "name": key}))
        os.write(self.fd, {"Enter": b"\r", "Tab": b"\t", "BSpace": b"\x7f", "Up": b"\x1b[A", "C-u": b"\x15", "C-c": b"\x03"}.get(key, key.encode()))
    def enter(self):
        """Runs the line; returns what the shell took it for."""
        self.press("Enter"); time.sleep(0.7)
        return re.sub(r"^\s*\d+\s+", "", Path(self.ran).read_text().splitlines()[-1])
    def close(self):
        os.kill(self.pid, signal.SIGKILL); os.waitpid(self.pid, 0); self.thread.join(2); os.close(self.fd)

class CommandLine(unittest.TestCase):
    SEEN = "storyline.txt  lanternA.txt  lanternB.txt  harbour\nledger.txt  missing-file.txt"
    def setUp(self):
        random.seed(11)
        self.folder = tempfile.TemporaryDirectory()
        self.shell = Shell(self.folder.name)
    def tearDown(self): self.shell.close(); self.folder.cleanup()
    def hands(self, **how):
        self.shell.keys.clear()
        made = hands.Hands(CALM | {"typing": [[8, 20]]} | how, self.shell.press, time.sleep, hands.CommandLine(self.shell.run))
        made.seen = self.SEEN
        return made
    def arrives(self, hand, text, but=None):
        hand.type(text)
        self.assertEqual(self.shell.enter().rstrip(), but or text)

    def test_the_line_is_read_up_to_the_cursor(self):
        self.assertEqual(hands.on_line("cat lxxx\b\b\b   \b\b\ban"), "cat lan")

    def test_tab_finishes_names(self):
        hand = self.hands(tab=[1])
        self.arrives(hand, "cat storyline.txt")
        self.assertIn("Tab", self.shell.keys)
        self.assertLess(len(self.shell.keys), len("cat storyline.txt"))
        self.arrives(hand, "wc -l storyline.txt | sort")
        self.arrives(hand, "ls harbour/ledger.txt")
        self.arrives(hand, "ls -d harbour", but="ls -d harbour/")          # As people leave it.
        for name in ("lanternA.txt", "lanternB.txt", "missing-file.txt"):  # Two alike, and one that is not there.
            self.arrives(hand, f"ls {name}")

    def test_a_line_that_would_wrap_is_typed_without_tab_or_up(self):
        self.shell.close()
        os.mkdir(f"{self.folder.name}/narrow")
        self.shell = Shell(f"{self.folder.name}/narrow", 80, "player@outpost:~")   # Room for 60 letters.
        hand = self.hands(tab=[1], recall=[1])
        text = "ls -l storyline.txt harbour/ledger.txt lanternA.txt storyline.txt"
        for line in (text, text, "cat " + "x" * 30 + "; cat storyline.txt"):
            self.shell.keys.clear()
            hand.type(line)
            self.assertNotIn("C-u", self.shell.keys)
            self.assertIn("Tab", self.shell.keys)   # Early in the line there is room.
            self.assertNotIn("Up", self.shell.keys)
            self.assertEqual(self.shell.enter().rstrip(), line)

    def test_a_wide_screen_has_room_for_tab(self):
        hand = self.hands(tab=[1])
        self.arrives(hand, "echo " + "x" * 80 + "; cat storyline.txt")
        self.assertIn("Tab", self.shell.keys)

    def test_up_fetches_what_was_typed_before(self):
        hand = self.hands(recall=[1], typing=[[60, 150]])
        for text in ("cat storyline.txt | head -20", "ls", "ls"): self.arrives(hand, text)
        self.shell.keys.clear()
        self.arrives(hand, "cat storyline.txt | head -20")
        self.assertEqual(self.shell.keys, ["Up", "Up", "Enter"])
        self.shell.keys.clear()
        self.arrives(hand, "cat storyline.txt | head -5")
        self.assertEqual(self.shell.keys, ["Up", "BSpace", "BSpace", "5", "Enter"])

    def test_a_line_that_ran_nothing_is_also_in_the_history(self):
        hand = self.hands(recall=[1])
        for text in ("cat storyline.txt", "# is anybody there", "cat storyline.txt"): self.arrives(hand, text)

    def test_a_line_is_cleared_and_started_again(self):
        for name in ("C-u", "C-c", "BSpace"):
            hand = self.hands(clear=[1, name], slips=[0.1, 0.4, 0])
            self.arrives(hand, "cat storyline.txt")
            self.assertIn(name, self.shell.keys)

    def test_everything_at_once(self):
        hand = self.hands(slips=[0.06, 0.4, 0], tab=[0.6], recall=[0.7], clear=[0.2, "C-u"])
        long = "ls -l storyline.txt lanternA.txt harbour/ledger.txt storyline.txt lanternB.txt | sort | uniq -c | sort -rn | head"   # Wraps.
        for text in ["cat storyline.txt", "cat lanternA.txt", long, "ls harbour/ledger.txt", "cat lanternB.txt", long + " | wc", "cat storyline.txt"] * 2:
            self.arrives(hand, text)

class Counting(unittest.TestCase):
    def table(self, *events):
        with tempfile.TemporaryDirectory() as folder:
            with open(f"{folder}/events.jsonl", "w") as file: file.writelines(json.dumps(e) + "\n" for e in events)
            return replay.typing(folder)

    def test_only_keys_at_the_prompt_count(self):
        n = self.table({"t": 0, "type": "prompt_status", "exit": 0}, key(1, "PageUp", note="scrollback"), key(1.1, "l"), key(1.2, "x"), key(1.3, "d"),
                       key(1.4, "Backspace"), key(1.5, "Backspace"), key(1.7, "s"), key(1.9, "Tab"), key(2, "Enter"), {"t": 2, "type": "command_start", "text": "ls"},
                       key(3, "Backspace"), key(3.1, "Tab"), key(3.2, "j"), {"t": 4, "type": "prompt_status", "exit": 2},
                       key(5, "Enter"), {"t": 5, "type": "prompt_status", "exit": 2}, key(6, "Tab", note="accepted suggestion"), key(7, "Up"))
        self.assertEqual({k: n[k] for k in ("keys", "commands", "failed", "erased", "tabs", "history", "lines")},
                         {"keys": 10, "commands": 1, "failed": 1, "erased": [2], "tabs": 1, "history": 1, "lines": [8]})
        self.assertEqual([round(g) for g in n["gaps"]], [100, 100, 100, 100, 200, 200, 100])

    def test_the_mouse_wheel_is_not_typing(self):
        start = {"t": 0, "type": "prompt_status", "exit": 0}
        typed = [key(1, "l"), key(1.2, "s"), key(3, "Up"), key(3.4, "Up"), key(3.425, "Up"), key(3.45, "Up"), key(5, "Down")]
        wheel = [key(2 + k // 3 * 0.016 + k % 3 * 0.0005, "Down") for k in range(9)] + [key(6 + k * 0.001, "Up") for k in range(3)]
        self.assertEqual(self.table(start, *sorted(typed + wheel, key=lambda e: e["t"])), self.table(start, *typed))
        self.assertEqual(self.table(start, *typed)["history"], 5)

    def test_the_table_never_shows_what_was_typed(self):
        with tempfile.TemporaryDirectory() as folder:
            with open(f"{folder}/events.jsonl", "w") as file:
                for e in [{"t": 0, "type": "prompt_status", "exit": 0}] + [key(k, c) for k, c in enumerate("sesame" * 8)] + [
                        {"t": 99, "type": "command_start", "text": "sesame"}]: file.write(json.dumps(e) + "\n")
            shown = subprocess.run([sys.executable, f"{play.HERE}/play.py", "hands", folder], capture_output=True, text=True, check=True).stdout
        self.assertIn("erasures per 100 keys", shown)
        self.assertNotIn("sesame", shown)

if __name__ == "__main__": unittest.main(warnings="ignore")
