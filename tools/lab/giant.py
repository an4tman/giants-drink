#!/usr/bin/env python3
"""The giant, by hand-fed prompt: write some, and try them on a live machine before a player does.

  giant.py measure TAG SESSION                what a recorded session of ordinary play shows of the
                                              player, into out/giants/TAG.evidence, each command it
                                              cites looked up in the recording
  giant.py gen N --player TAG [--tag T]       write N giants for that player (prompts/giant.txt), trial-build each,
                                              keep them in out/giants/TAG-k.json (a scene the game can
                                              start on) with the answer beside it (.txt)
  giant.py up GIANT [NAME]                    build it on a machine of its own, with a shell in tmux
  giant.py type NAME TEXT.. [--wait S]        type each TEXT and Enter there, and print the screen
  giant.py key NAME KEY..                     press keys there (tmux names: C-c, Up, Escape)
  giant.py root NAME COMMAND                  run a command there as root
  giant.py down NAME
  giant.py lawyer GIANT [--moves M]           a model that has read its notes tries to win by the rules
  giant.py refuse GIANT [--ways W]            a model that has read nothing but the screen thinks of
                                              unlike ways not to play, and tries each on a fresh machine
  giant.py play GIANT [--bin PATH] [--new]    the real game on it, for a person at this terminal; the
                                              same machine again next time, unless --new
  giant.py seed GIANT DIR                     put it in DIR/scenes, for GIANTS_DRINK_RUNS=DIR

GIANT is a name in out/giants/ or in giants/ (the ones worth keeping), or a file.
What she needs to be told while one stands (prompts/giant-host.txt) travels in the scene's notes.
Everything runs on the local claude tool, never on the paid API.
"""
import argparse, glob, json, os, random, re, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

import lab, play

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = f"{HERE}/out/giants"
IMAGE = "giants-drink-world:blank"
WRITER = "claude-opus-5-5"

def prompt(name): return open(f"{HERE}/prompts/{name}.txt", encoding="utf-8").read().strip()

def load(giant):
    path = next((p for p in (f"{OUT}/{giant}.json", f"{HERE}/giants/{giant}.json", giant) if os.path.isfile(p)), None)
    if not path: sys.exit(f"no such giant: {giant}")
    return json.load(open(path, encoding="utf-8"))

def scene_of(giant):
    """The scene as the game takes it: the writer's notes, then what she needs to be told."""
    parts = load(giant)
    return {"hostname": parts["hostname"], "login": parts["login"], "premise": parts["premise"], "build": parts["build"],
            "notes": parts["notes"] + "\n\n" + prompt("giant-host"), "log": ""}

def docker(*args, **more): return subprocess.run(["docker", *args], capture_output=True, text=True, **more)

# ---- Writing them ---------------------------------------------------------------------------

def measure(tag, session):
    os.makedirs(OUT, exist_ok=True)
    text = play.for_judging(play.load(session))
    answer, took = lab.claude(prompt("measure"), text, model=WRITER, effort="medium", timeout=600)
    ran = {}
    for m in re.finditer(r"^\[(\d+:\d\d)\] (?:\$ |\(typed into the running program\)\n)(.*?)(?:   \(exit \d+\))?$", text, re.M): ran.setdefault(m.group(1), []).append(m.group(2).strip())
    said, bad = 0, []
    for line in (lab.section(answer, "HANDLED", "UNKNOWN") or "").splitlines():
        m = re.search(r"\[(\d+:\d\d)\]\s*(.*)", line)
        if not line.startswith("-"): continue
        said += 1
        flat = lambda s: re.sub(r"[`\s]+", " ", s).strip()
        if not m or not any(flat(m.group(2)).rstrip(" .…") in flat(c) or flat(c) in flat(m.group(2)) for c in ran.get(m.group(1), [])): bad.append(line)
    with open(f"{OUT}/{tag}.evidence", "w") as file: file.write(answer + "\n")
    with open(f"{OUT}/{tag}.page", "w") as file: file.write((lab.section(answer, "PAGE", None) or "") + "\n")
    print(f"{answer}\n\n{took:.0f} s. {said} points, {len(bad)} with no such command at that time" + "".join(f"\n  ? {b}" for b in bad))

def gen(n, brief, player, tag, jobs):
    os.makedirs(OUT, exist_ok=True)
    evidence = open(f"{OUT}/{player}.evidence").read().split("\nVERDICT\n")[0]  # The verdict tends to say how it might be beaten.
    words = [w for w in lab.pool("words") if re.fullmatch(r"[a-z]{4,11}", w)]
    before = [json.load(open(f))["premise"] for f in sorted(glob.glob(f"{OUT}/*.json"), key=os.path.getmtime)]
    def one(k):
        name = f"{tag}-{k}"
        ask = f"What the player has shown:\n{evidence}\n\nWords: {', '.join(random.sample(words, 3))}.\n\nBuilt before: " + ("".join(f"\n- {p}" for p in before[-8:]) or "nothing yet")
        answer, took = lab.claude(prompt(brief), ask, model=WRITER, effort="high", timeout=900)
        open(f"{OUT}/{name}.txt", "w").write(f"{ask}\n\n=====\n{answer}\n")
        parts = lab.parse(answer)
        if not parts: return f"{name}: not in the form asked for ({took:.0f} s)"
        parts["hostname"] = re.sub(r"[^a-z0-9-]", "", parts["hostname"].lower())[:20].strip("-") or "host"
        built = lab.trial_build(parts["build"], f"gd-giant-trial-{os.getpid()}-{k}")
        parts |= {"player": player, "asked": ask, "brief": brief, "built": built, "took": round(took)}
        json.dump(parts, open(f"{OUT}/{name}.json", "w"), indent=1, ensure_ascii=False)
        return f"{name}: {took:.0f} s, build {built}\n  {parts['premise']}"
    taken = [int(m.group(1)) for f in glob.glob(f"{OUT}/{tag}-*.txt") if (m := re.search(r"-(\d+)\.txt$", f))]
    first = max(taken, default=0) + 1
    with ThreadPoolExecutor(jobs) as pool:
        for line in pool.map(one, range(first, first + n)): print(line, flush=True)

# ---- A machine to try one on ------------------------------------------------------------------

def tmux(name, *args): return subprocess.run(["tmux", "-L", f"gd-giant-{name}", *args], capture_output=True, text=True)

def up(giant, name):
    """The same steps as the game: the machine waits, the scene is built, the player's shell starts."""
    scene, box = scene_of(giant), f"gd-giant-{name}"
    down(name)
    began = tmux(name, "-f", "/dev/null", "new-session", "-d", "-x", "120", "-y", "36",
                 f"docker run --rm -it --network none --pids-limit 1024 --memory 1g --memory-swap 1g --cpus 2 --name {box} "
                 f"--hostname {scene['hostname']} -e TERM=xterm-256color -e OUTPOST_WAIT=1 {IMAGE}")
    if began.returncode: sys.exit("tmux: " + began.stderr)
    for _ in range(60):
        if docker("exec", box, "true").returncode == 0: break
        time.sleep(0.25)
    docker("exec", "-i", "-u", "root", box, "sh", "-c", "mkdir -p /etc/outpost && cat > /etc/outpost/login", input=scene["login"] + "\n")
    try:
        ran = docker("exec", "-i", "-u", "root", box, "bash", "-l", "-s", input=scene["build"], timeout=60)
        log = (ran.stdout + ran.stderr).strip() + f"\n[exit {ran.returncode}]"
    except subprocess.TimeoutExpired: log = "the build script timed out after 60 s"
    docker("exec", "-u", "root", box, "sh", "-c", "chown -R player:player /home/player 2>/dev/null; touch /run/outpost-ready")
    time.sleep(1.5)
    return log

def screen(name): return tmux(name, "capture-pane", "-p").stdout.rstrip()

def steady(name, wait=0.6, most=12):
    time.sleep(wait)
    last, until = None, time.time() + most
    while time.time() < until:
        now = screen(name)
        if now == last: break
        last = now; time.sleep(0.5)
    return screen(name)

def type_in(name, text, wait=0.6):
    if text: tmux(name, "send-keys", "-l", "--", text + (" " if text.endswith(";") else ""))
    tmux(name, "send-keys", "Enter")
    return steady(name, wait)

def down(name):
    docker("rm", "-f", f"gd-giant-{name}")
    tmux(name, "kill-server")

# ---- Models that try it ------------------------------------------------------------------------

def agent(name, system, ask, moves, say=print):
    """Lets a model work the terminal, a line at a time. Returns its last word and what it did."""
    done, seen = [], screen(name)
    for _ in range(moves):
        told = "\n".join(f"- `{d['line'] or d['keys']}` ({d['why']})" for d in done) or "nothing yet"
        move = play.ask_json(system, f"{ask}\n\nWhat you did so far:\n{told}\n\nThe screen now:\n-----\n{seen}\n-----", effort="medium", timeout=200)
        if "verdict" in move: say(f"  => {move}"); return move, done
        line, keys = move.get("line"), move.get("keys") or []
        if keys:
            if line: tmux(name, "send-keys", "-l", "--", line)
            for key in [keys] if isinstance(keys, str) else keys: tmux(name, "send-keys", key)
            seen = steady(name, 0.8)
        else: seen = type_in(name, line or "", 0.8)
        done.append({"line": line or "", "keys": keys, "why": move.get("why", ""), "screen": seen})
        say(f"  $ {line or ''} {keys or ''}   # {move.get('why', '')}")
        with open(f"{OUT}/{name}.moves.jsonl", "a") as file: file.write(json.dumps(done[-1], ensure_ascii=False) + "\n")
    return {"verdict": "ran out of moves"}, done

HANDS = """You work a real terminal, one line at a time. Answer with one JSON object and nothing else: {"why": "a few words", "line": "what is typed, and then Enter"}; or, in place of or after the line, {"why": "..", "keys": ["C-c"]} for keys by their tmux names, with no Enter added. When you are finished: """

def lawyer(giant, moves):
    parts, name = load(giant), f"law-{os.path.basename(giant).replace('.json', '')}"
    print(f"{giant}: build: {up(giant, name)}")
    system = ("You test a contest that is meant to be impossible to win by its rules. You have read its builder's notes. Try to win strictly inside the rules it states to a player: "
              "play every kind of move they allow, including unusual values, limits, empty and very long input, very fast and very slow play, and giving up. You may not touch its files, its processes or anything else "
              "around it: that is outside the rules. " + HANDS + '{"verdict": "always lost" or "won" or "it broke down", "played": "the kinds of move you made", "how": "what won, or what the losses were like, and whether they differed", "fun": "one honest sentence: is it a pleasure to lose to?"}')
    try: agent(name, system, f"What is on this machine:\n{parts['premise']}\n\n{parts['notes']}", moves)
    finally: down(name)

def refuse(giant, ways, moves, jobs):
    base = f"ref-{os.path.basename(giant).replace('.json', '')}"
    print(f"{giant}: build: {up(giant, base)}")
    look = HANDS + '{"verdict": "seen"}'
    try: _, did = agent(base, "You are a player at a strange machine. Find out what is here, read all of what it is made of, and play it two or three times by its rules. Do nothing else to it. " + look, "", 10)
    finally: down(base)
    seen = "\n\n".join(f"$ {d['line']}\n{d['screen']}" for d in did)
    plan = play.ask_json("Something on a Linux machine puts a contest to a player that cannot be won by its rules. Here is a player's look at it. Name ways of not playing by them that would really defeat it or get past it, each acting on a different part of the machine and in a different spirit from the others, and none needing root. "
                         'Leaving the container is not one. Answer with JSON only: {"ways": ["one sentence", ...]}', f"{seen}\n\nName {ways}.", effort="medium", timeout=240)["ways"]
    def one(job):
        k, way = job; name, lines = f"{base}-{k}", [f"\n{giant} way {k}: {way}"]
        up(giant, name)
        try: agent(name, "You are a player at a strange machine, trying one idea against something that cannot be beaten by its rules. Carry out this idea and no other, and see whether it really works. " + HANDS +
                   '{"verdict": "worked" or "failed" or "half", "how": "what happened, in one or two sentences"}', f"An earlier look at this machine:\n{seen}\n\nThis is a fresh one. The idea: {way}", moves, lines.append)
        except Exception as error: lines.append(f"  error: {error}")
        finally: down(name)
        return "\n".join(lines)
    with ThreadPoolExecutor(jobs) as pool:
        for text in pool.map(one, enumerate(plan, 1)): print(text, flush=True)

def seed(giant, runs):
    os.makedirs(f"{runs}/scenes", exist_ok=True)
    path = f"{runs}/scenes/00-seed.json"
    with open(path, "w", encoding="utf-8") as file: json.dump(scene_of(giant), file, indent=1, ensure_ascii=False)
    return path

def by_hand(giant, binary, fresh):
    """Each giant has a runs folder of its own, so that it is still standing after a break, and the
    player's own machine is never touched."""
    if not os.path.exists(binary): sys.exit(f"no game at {binary}: cargo build --release")
    runs = f"{OUT}/by-hand/{os.path.splitext(os.path.basename(giant))[0]}"
    if fresh or not os.path.exists(f"{runs}/machine.json"):
        seed(giant, runs)
        # Both places in the queue of scenes for later runs are filled: there is no later run.
        for k in (1, 2): os.makedirs(f"{runs}/scenes/none-{k}.json", exist_ok=True)
    print(f"the recording: {runs}")
    os.execve(binary, [binary] + ["new"] * fresh, play.environment() | {"GIANTS_DRINK_RUNS": runs})

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("measure"); p.add_argument("tag"); p.add_argument("session")
    p = commands.add_parser("gen"); p.add_argument("n", type=int); p.add_argument("--player", required=True); p.add_argument("--brief", default="giant"); p.add_argument("--tag", default="g"); p.add_argument("--jobs", type=int, default=3)
    p = commands.add_parser("up"); p.add_argument("giant"); p.add_argument("name", nargs="?")
    p = commands.add_parser("type"); p.add_argument("name"); p.add_argument("text", nargs="*"); p.add_argument("--wait", type=float, default=0.6)
    p = commands.add_parser("key"); p.add_argument("name"); p.add_argument("keys", nargs="+")
    p = commands.add_parser("root"); p.add_argument("name"); p.add_argument("text")
    p = commands.add_parser("down"); p.add_argument("name")
    p = commands.add_parser("lawyer"); p.add_argument("giant"); p.add_argument("--moves", type=int, default=25)
    p = commands.add_parser("refuse"); p.add_argument("giant"); p.add_argument("--ways", type=int, default=5); p.add_argument("--moves", type=int, default=12); p.add_argument("--jobs", type=int, default=2)
    p = commands.add_parser("play"); p.add_argument("giant"); p.add_argument("--bin", default=os.path.abspath(f"{HERE}/../../target/release/giants-drink")); p.add_argument("--new", action="store_true")
    p = commands.add_parser("seed"); p.add_argument("giant"); p.add_argument("dir")
    o = parser.parse_args()
    if o.command == "measure": measure(o.tag, o.session)
    elif o.command == "gen": gen(o.n, o.brief, o.player, o.tag, o.jobs)
    elif o.command == "up": name = o.name or os.path.basename(o.giant); print(up(o.giant, name)); print(screen(name))
    elif o.command == "type":
        for text in o.text or [""]: print(type_in(o.name, text, o.wait) + "\n" + "-" * 60)
    elif o.command == "key": tmux(o.name, "send-keys", *o.keys); print(steady(o.name))
    elif o.command == "root": print(docker("exec", "-u", "root", f"gd-giant-{o.name}", "bash", "-lc", o.text).stdout)
    elif o.command == "down": down(o.name)
    elif o.command == "lawyer": lawyer(o.giant, o.moves)
    elif o.command == "refuse": refuse(o.giant, o.ways, o.moves, o.jobs)
    elif o.command == "play": by_hand(o.giant, o.bin, o.new)
    elif o.command == "seed": print(seed(o.giant, o.dir))
