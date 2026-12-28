"""The hands of a simulated player: how a text the player decided on is typed.

The model decides what to type and never mistypes; people do, and Jane reads how a line was typed. So
the hands add the slips and the going back, the uneven beat, and the habits of the command line: Tab,
Up, starting a line again. How much of each is in the persona file (players/X.txt):

  typing: 50-130          ms from one letter to the next; one in ten is quicker, one in ten slower
  slips: 0.02 0.45 0.1    how often a letter goes wrong; how many of those are seen at once, and
                          how many never. The others are seen a few letters later
  tab: 0.6                how many of the names they have seen are finished with Tab
  recall: 0.7             how often a line much like a recent one is fetched with Up
  clear: 0.02 C-u         how often they give up on a line half way, and the key they do it with:
                          C-u, C-c, or BSpace held down
"""
import json, math, os, random, re, time

import replay

ROWS = ("qwertyuiop[", "asdfghjkl;'", "zxcvbnm,./", "1234567890-=")
NEIGHBOURS = {c: row[max(0, k - 1):k] + row[k + 1:k + 2] for row in ROWS for k, c in enumerate(row)}

class CommandLine:
    """What stands on the shell's command line, read from the recording of the shell's output,
    where nothing is drawn over it. The game writes that out half a second after things go quiet."""
    def __init__(self, run):
        self.run, self.place, self.tail = run, 0, ""
        self.wide, self.prompt = 80, ""

    def raw(self):
        """The shell's output since its last prompt, or None while a command runs."""
        with open(os.path.join(self.run, "screen.cast"), "rb") as file:
            file.seek(self.place)
            new = file.read()
        whole = new.rfind(b"\n") + 1
        self.place += whole
        for row in new[:whole].splitlines():
            row = json.loads(row)
            if isinstance(row, dict): self.wide = row["width"]
            elif row[1] == "o": self.tail += row[2]
            elif row[1] == "r": self.wide = int(row[2].split("x")[0])
        at = self.tail.rfind("\x1b]133;B")
        if at > 0:
            self.prompt = on_line(self.tail[:at].rpartition("\x1b]133;A")[2].partition("\x07")[2])
            self.tail = self.tail[at:]
        begun = re.match(r"\x1b\]133;B(?:\x07|\x1b\\)", self.tail)
        return self.tail[begun.end():] if begun and "\x1b]133;C" not in self.tail else None

    def fits(self, length):
        """Whether a line so long stays on one row of the screen. What the shell writes when a line
        wraps cannot be read here, so then there is no Tab and no Up."""
        return len(self.prompt) + length < self.wide - 1

    def written(self):
        """When the recording was last written to."""
        return os.stat(os.path.join(self.run, "events.jsonl")).st_mtime

    def past(self):
        """The commands so far, as Up brings them back: one that was repeated is kept once."""
        lines = []
        for e in replay.read_events(self.run):
            text = (e.get("text") or "").strip() if e["type"] == "command_start" else ""
            if text and lines[-1:] != [text]: lines.append(text)
        return lines

def on_line(raw):
    """The command line as text, given what the shell wrote after the prompt."""
    # Up to the cursor: letters may be erased by writing spaces over them.
    return replay.rows(raw + "\x1b[K")[-1]

def alike(a, b):
    """How many letters two texts begin with in common."""
    return len(os.path.commonprefix([a, b]))

class Hands:
    """`how` is the persona's settings, `press` takes a key by its tmux name or a character, `rest`
    seconds. `shell` is a CommandLine; without one there is no Tab, Up or clearing."""
    def __init__(self, how, press, rest, shell=None):
        self.how, self.tap, self.rest, self.shell = how, press, rest, shell
        low, high = how["typing"][0]
        self.beat, self.sway = math.sqrt(low * high) / 1000, math.log(high / low) / 2.56
        self.line = ""   # What they have put on the line, slips and all.
        self.seen = ""   # What they have read: names in it can be finished with Tab.
        self.pressed = 0  # When they last pressed a key.

    def often(self, habit): return random.random() < self.how.get(habit, [0])[0]

    def press(self, key):
        self.tap(key)
        self.pressed = time.time()

    def wait(self, beats): self.rest(self.beat * beats * random.lognormvariate(0, self.sway))

    def type(self, text):
        """Types a text. What arrives is that text, but for the slips that nobody saw, and a space
        or slash that Tab leaves behind a name."""
        # Habits need a shell that waits with an empty line; further lines are typed ahead.
        at_prompt = self.shell is not None and self.shell.raw() is not None and on_line(self.shell.raw()) == ""
        for k, part in enumerate(re.split("([\n\t])", text)):
            if part in ("\n", "\t"): self.wait(2); self.press("Enter" if part == "\n" else "Tab")
            elif part: self.write_line(part, at_prompt and k == 0)

    def write_line(self, text, at_prompt):
        self.line, done = "", 0
        if at_prompt:
            if self.often("clear") and len(text) > 5:
                self.write(text[:random.randrange(3, len(text))])
                self.start_again()
            if self.often("recall"): done = self.recall(text)
        if not self.write(text, done, at_prompt):
            self.start_again("C-u")
            self.write(text)

    # -- Letters

    def pause(self, before, after):
        """The time before a letter: words come in bursts, with a breath where the next one has
        to be thought of or a symbol looked for."""
        beats, think = 1, 0.02
        if before == " ": beats, think = 1.3, 0.15
        elif not before.isalnum(): beats, think = 1.4, 0.05
        if after == " ": beats, think = 0.9, 0.08
        elif not after.isalnum(): beats, think = 1.9, 0.15
        self.wait(beats)
        # Who types slowly also stops more often to look for a key.
        if random.random() < think * max(1, self.beat / 0.1): self.wait(random.uniform(4, 14))

    def put(self, letters):
        for c in letters:
            self.pause(self.line[-1:] or "a", c)
            self.press(c)
            self.line += c

    def erase(self, count):
        """Backspace so many times: taps, or the key held down when there is much to erase."""
        self.wait(3)
        for k in range(count):
            self.press("BSpace")
            if count > 6 and k > 1: self.rest(0.035)
            else: self.wait(1)
        self.line = self.line[:max(0, len(self.line) - count)]
        self.wait(1.2)

    def slip(self, text):
        """What the fingers make of the beginning of `text`: (what they type, for how many letters)."""
        c, two = text[0], text[:2]
        near = NEIGHBOURS.get(c.lower())
        kinds = ["swapped"] * 5 + ["missed"] * 5 if c == " " else ["beside"] * (8 if near else 0) + ["swapped"] * 5 + ["doubled"] * 3 + ["missed"] * 4
        kind = random.choice(kinds)
        if kind == "beside": return random.choice(near), 1
        if kind == "doubled": return c + c, 1
        if len(two) < 2: return c, 1
        return (two[::-1], 2) if kind == "swapped" else (two[1], 2)

    def write(self, text, at=0, names=False):
        """Types text[at:]; what comes before is on the line. False when the line went astray."""
        back, wrong, notice, tab = None, 0, 0, None   # A slip they will see: where, its letters, when.
        while at < len(text) or back is not None:
            if back is not None and (notice <= 0 or at >= len(text)):
                self.erase(wrong)
                at, back = back, None
                continue
            if names and back is None:
                if text[at - 1:at] in (" ", "/"): tab = self.to_complete(text, at)
                if tab == at:
                    tab, at = None, self.complete(text, at)
                    if at is None: return False
                    continue
            letters, count = text[at], 1
            if random.random() < self.how["slips"][0]: letters, count = self.slip(text[at:])
            right = alike(letters, text[at:])
            self.put(letters)
            if back is not None: wrong += len(letters); notice -= 1
            elif right == len(letters): count = right   # Two of the same swapped, say.
            else:
                _, at_once, never = self.how["slips"]
                if random.random() >= never:
                    back, wrong = at + right, len(letters) - right
                    notice = 0 if random.random() < at_once / (1 - never) else 1 + int(random.expovariate(1 / 3.5))
            at += count
        return True

    # -- Habits of the command line

    def start_again(self, key=None):
        key = key or self.how["clear"][1]
        self.wait(5)
        if key == "BSpace": self.erase(len(self.line) + 2)
        else: self.press(key)
        self.line = ""
        self.wait(6)

    def answer(self, good):
        """Waits until the shell has answered the last key with what `good` accepts, given the line
        and the raw output. Returns the line, or None when that does not come."""
        while time.time() < self.pressed + 2.5:
            self.rest(0.1)
            # Anything written sooner may lack the last letters.
            if self.shell.written() < self.pressed + 0.4: continue
            raw = self.shell.raw()
            if raw is not None and good(on_line(raw), raw): return on_line(raw)
        return None

    def to_complete(self, text, at):
        """Where in the name that starts at `at` they will press Tab, or None."""
        name = re.match(r"[\w.+~-]*", text[at:]).group(0)
        read = re.search(rf"(?<![\w.-]){re.escape(name)}(?![\w-])", self.seen)
        # People do it for names they saw on the screen, not for options, commands or words.
        if len(name) < 5 or not self.shell.fits(len(self.line) + len(name)) or name[0] == "-" or not read or re.search(r"(^|[;|&]) *$", text[:at]): return None
        if text[:1] == "#" or text[:at].count("'") % 2 or text[:at].count('"') % 2: return None
        return at + random.randint(2, min(4, len(name) - 2)) if self.often("tab") else None

    def complete(self, text, at):
        """Tab, and a look at what the shell made of it. Returns how far the text has got."""
        self.wait(1)
        self.press("Tab")
        # It writes the rest of the name, or rings the bell when it cannot tell.
        line = self.answer(lambda line, raw: line.startswith(self.line) and (line != self.line or raw.endswith("\x07")))
        if line is None: return None
        got, right = line[len(self.line):], alike(line[len(self.line):], text[at:])
        self.line = line
        if not got and random.random() < 0.4:
            before = self.shell.raw()
            self.wait(2)
            self.press("Tab")   # Once more, for the list of what there is.
            if self.answer(lambda line, raw: raw != before and ("possibilities?" in raw or line == self.line)) is None: return None
            if "possibilities?" in (self.shell.raw() or ""): self.press("n")
        at += right
        # A name that is whole gets a space, a folder a slash. Behind the last word it stays there.
        ends = at == len(text) and got[right:] in (" ", "/") or text[at:at + 1] == " " and got[right:] == "/"
        if len(got) > right and not ends: self.erase(len(got) - right)
        elif got: self.wait(3)
        return at

    def recall(self, text):
        """Fetches a line like this one with Up. Returns how much of the text is there."""
        past = self.shell.past()[:-7:-1]
        def left(old): return len(old) + len(text) - 2 * alike(old, text)   # Keys it still takes.
        ups = min(range(len(past)), key=lambda k: left(past[k]) + k, default=None)
        if ups is None or len(text) < 4 or left(past[ups]) + ups >= len(text) * 0.6: return 0
        old = past[ups]
        if not self.shell.fits(max(map(len, past[:ups + 1]))): return 0
        for _ in range(ups + 1): self.press("Up"); self.wait(1.5)
        # Lines that ran nothing are in the shell's history too, so it may be further up.
        for _ in range(3):
            line = self.answer(lambda line, raw: line.rstrip() == old)
            if line is not None:
                self.line, same = line, alike(line, text)
                if line.rstrip() != text: self.erase(len(line) - same)
                return same
            self.press("Up")
        self.start_again("C-u")
        return 0
