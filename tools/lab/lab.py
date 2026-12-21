#!/usr/bin/env python3
"""Prompt experiments for the scene writer and the designer, on the local claude tool.

Each variant is a prompt in prompts/NAME.txt ({MACHINE} and {FORMAT} are filled from
prompts/_machine.txt and _format.txt; a first line "#seed words" adds three random dictionary
words to each request). Scenes are written with no memory of each other, which is the hard
case: it shows how alike a prompt's scenes are when nothing but the prompt keeps them apart.

  lab.py gen VARIANT[,VARIANT..] N        write N scenes per variant, trial-build each in docker
  AHEAD=1 lab.py gen VARIANT N            the same at the write-ahead pace (slow, rich)
  lab.py judge TAG VARIANT[,..] [REPS]    blind judges score all those scenes together and
                                          group the ones that are the same idea
  lab.py chain DESIGNER[,..] SCENE[,..]   three consecutive designs on each scene (e.g. W2-1)
  lab.py judgechains TAG DESIGNER[,..]    judges score how each chain progresses
  lab.py show VARIANT                     one line per scene

Variants on file: cur (the long prompt with candidates, before), W2 (shipped scene writer),
Dw (shipped designer, less its memory of tricks), and the others that were tried.
"""
import json, os, random, re, subprocess, sys, tempfile, time, glob
from concurrent.futures import ThreadPoolExecutor

SEEDS = {}
AHEAD = bool(os.environ.get("AHEAD"))
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.expanduser("~/giants-drink")
CLAUDE = os.path.expanduser("~/.local/bin/claude")
MODEL = "claude-opus-5-5"

def claude(system, ask, model=MODEL, effort="low", timeout=600):
    began = time.time()
    run = subprocess.run(
        [CLAUDE, "-p", "--output-format", "text", "--system-prompt", system, "--model", model, "--effort", effort,
         "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--no-session-persistence"],
        input=ask, capture_output=True, text=True, timeout=timeout, cwd=tempfile.gettempdir())
    return run.stdout.strip(), time.time() - began

def section(text, label, nxt):
    text = "\n" + text.strip() + "\n"
    i = text.find(f"\n{label}\n")
    if i < 0: return None
    i += len(label) + 2
    j = text.find(f"\n{nxt}\n", i) if nxt else len(text)
    if j < 0: return None
    return text[i:j].strip("\n")

def parse(answer):
    parts = {}
    labels = ["HOSTNAME", "LOGIN", "PREMISE", "BUILD", "NOTES"]
    for k, label in enumerate(labels):
        got = section(answer, label, labels[k + 1] if k + 1 < len(labels) else None)
        if not got or not got.strip(): return None
        parts[label.lower()] = got.strip()
    ideas = section(answer, "IDEAS", "HOSTNAME") or ""
    parts["ideas"] = [re.sub(r"^[\d.):\- ]+", "", l.strip()) for l in ideas.splitlines() if l.strip()]
    parts["build"] = "\n".join(l for l in parts["build"].splitlines() if not l.strip().startswith("```"))
    return parts

def trial_build(script, name):
    subprocess.run(["docker", "rm", "-f", name], capture_output=True)
    up = subprocess.run(["docker", "run", "-d", "--rm", "--name", name, "--network", "none", "--pids-limit", "1024",
                         "--memory", "1g", "--entrypoint", "sleep", "giants-drink-world:blank", "120"], capture_output=True, text=True)
    if up.returncode: return "no container: " + up.stderr[-200:]
    try:
        run = subprocess.run(["docker", "exec", "-i", "-u", "root", name, "bash", "-l", "-s"], input=script,
                             capture_output=True, text=True, timeout=60)
        return "ok" if run.returncode == 0 else f"exit {run.returncode}: {(run.stderr or run.stdout)[-300:]}"
    except subprocess.TimeoutExpired:
        return "timed out"
    finally:
        subprocess.run(["docker", "rm", "-f", name], capture_output=True)

def pool(kind):
    """Words from the world image's dictionary, or the names of its programs and manual pages."""
    path = f"{HERE}/{kind}.txt"
    if not os.path.exists(path):
        command = ("cat /usr/share/dict/words" if kind == "words" else
                   "ls /usr/share/man/man1 /usr/share/man/man5 /usr/share/man/man8 | grep gz | sed 's/.gz$//'; ls /usr/bin /usr/sbin | grep -v :")
        listing = subprocess.run(["docker", "run", "--rm", "--network", "none", "--entrypoint", "sh", "giants-drink-world:blank", "-c", command],
                                 capture_output=True, text=True).stdout.split()
        if kind == "words": listing = [w for w in listing if re.fullmatch(r"[a-z]{4,11}", w)]
        open(path, "w").write("\n".join(sorted(set(listing))))
    return open(path).read().split()

def seed_for(kind):
    if kind == "words":
        return "Words: " + ", ".join(random.sample(pool("words"), 3)) + "."
    if kind == "words+names":
        return ("Words: " + ", ".join(random.sample(pool("words"), 3)) + ".\nInitials for any names: "
                + ", ".join(random.sample("ABCDEFGHIJKLMNOPRSTUVWYZ", 4)) + ".")
    if kind == "things":
        return "Things on this machine: " + ", ".join(random.sample(pool("things"), 3)) + "."
    if kind == "letters":
        return "Letters: " + ", ".join(f"{k + 1} {c.upper()}" for k, c in enumerate(random.sample("abcdefghijklmnoprstuvw", 12))) + "."
    return ""

def variant(name):
    text = open(f"{HERE}/prompts/{name}.txt").read().strip()
    global SEEDS
    SEEDS[name] = ""
    if text.startswith("#seed "):
        first, text = text.split("\n", 1)
        SEEDS[name] = first.split()[1]
        text = text.strip()
    shared = {k: open(f"{HERE}/prompts/_{k}.txt").read().strip() for k in ("machine", "format")}
    ideas = 0 if "{NOIDEAS}" in text else 12
    text = text.replace("{NOIDEAS}", "").replace("{MACHINE}", shared["machine"]).replace("{FORMAT}", shared["format"])
    if not ideas:
        text = text.replace("with nothing before IDEAS:\nIDEAS\nthe {IDEAS} candidates\n", "with nothing before HOSTNAME:\n")
    if AHEAD:
        text = (text.replace("{IDEAS}", "thirty").replace("{DETAILS}", "Five to eight").replace("{NOTES}", "400")
                .replace("{SIZE}", "It is as rich as it needs to be: nobody is waiting while you write, so take the room to make each detail exact and the machine feel lived in. The build script must still finish in under 30 seconds."))
    text = (text.replace("{IDEAS}", "twelve").replace("{DETAILS}", "Four or five").replace("{NOTES}", "200")
            .replace("{SIZE}", "It is small: the player is waiting at a blank screen while you write, so a build script of at most 40 lines, with no generated filler and no long texts."))
    return text, ideas

def gen_one(name, index):
    system, ideas = variant(name)
    number = random.randint(4, 12)
    seed = seed_for(SEEDS.get(name, ""))
    ask = (f"Write the scene for candidate number {number}.\n\nCandidates used on earlier runs: none yet" if ideas
           else "Write the scene.\n\nPremises used on earlier runs: none yet")
    if seed: ask = seed + "\n\n" + ask
    answer, secs = claude(system, ask, effort="medium" if AHEAD else "low", timeout=1200)
    scene = parse(answer)
    if AHEAD: name = name + "ahead"
    out = {"variant": name, "index": index, "number": number, "seed": seed, "secs": round(secs, 1), "words_in_prompt": len(system.split()), "answer": answer, "scene": scene}
    if scene:
        out["built"] = trial_build(scene["build"], f"gd-lab-{name}-{index}-{os.getpid()}")
        if ideas and len(scene["ideas"]) >= number: scene["idea"] = scene["ideas"][number - 1]
    os.makedirs(f"{HERE}/out", exist_ok=True)
    json.dump(out, open(f"{HERE}/out/{name}-{index}.json", "w"), indent=1)
    return out

def load(names):
    rows = []
    for name in names:
        for f in sorted(glob.glob(f"{HERE}/out/{name}-*.json")):
            rows.append(json.load(open(f)))
    return rows

JUDGE = """You judge opening scenes written for a game played in a real Linux shell: the player is given no task and finds a quiet machine with a few details wrong, all for one hidden reason. Later challenges are built on the scene.

Score each scene from 1 to 10, using the whole range and comparing them with each other:
- originality: how far it is from what you would expect such a game to do
- pull: how much an experienced Unix user would want to keep poking
- breadth: how many different kinds of shell work it gives later challenges a reason for

Then group scenes that are essentially the same idea, or that turn on the same central mechanism even under a different story.

Answer with JSON only: {"scores": {"<id>": [originality, pull, breadth]}, "groups": [["<id>", "<id>"]], "best": ["<id>", "<id>", "<id>"], "worst": ["<id>", "<id>", "<id>"], "remarks": "two sentences on what the weakest ones have in common"}. Put a scene in "groups" only if it shares a group with at least one other."""

def judge(tag, names, reps):
    rows = [r for r in load(names) if r["scene"]]
    results = []
    def one(rep):
        order = rows[:]; random.Random(rep * 7919 + 1).shuffle(order)
        ids = {f"S{k + 1:02d}": r for k, r in enumerate(order)}
        body = "\n\n".join(f"## {i}\nHost: {r['scene']['hostname']}\nLogin lines: {r['scene']['login']}\nHidden reason: {r['scene']['premise']}\nPlanted details: {' '.join(r['scene']['notes'].split()[:260])}" for i, r in ids.items())
        answer, secs = claude(JUDGE, body, model="claude-sonnet-5-5", effort="medium")
        m = re.search(r"\{.*\}", answer, re.S)
        try: verdict = json.loads(m.group(0))
        except Exception: return {"rep": rep, "error": answer[:300]}
        key = lambda i: f"{ids[i]['variant']}-{ids[i]['index']}" if i in ids else i
        return {"rep": rep, "scores": {key(i): v for i, v in verdict.get("scores", {}).items()},
                "groups": [[key(i) for i in g] for g in verdict.get("groups", [])],
                "best": [key(i) for i in verdict.get("best", [])], "worst": [key(i) for i in verdict.get("worst", [])],
                "remarks": verdict.get("remarks", "")}
    with ThreadPoolExecutor(reps) as pool: results = list(pool.map(one, range(reps)))
    json.dump(results, open(f"{HERE}/out/judge-{tag}.json", "w"), indent=1)
    print(f"{'variant':10} {'n':>2} {'built':>5} {'secs':>5} {'prompt':>6} | {'orig':>5} {'pull':>5} {'brdth':>5} | {'best':>4} {'worst':>5} {'in-variant dupes':>16} {'any dupes':>9}")
    for name in names:
        mine = [r for r in load([name])]
        ok = [r for r in mine if r["scene"]]
        keys = [f"{name}-{r['index']}" for r in ok]
        sc = [v for res in results if "scores" in res for k, v in res["scores"].items() if k in keys and len(v) == 3]
        avg = lambda j: sum(v[j] for v in sc) / max(1, len(sc))
        good = [res for res in results if "scores" in res]
        best = sum(k in keys for res in good for k in res["best"]) / max(1, len(good))
        worst = sum(k in keys for res in good for k in res["worst"]) / max(1, len(good))
        # scenes of this variant grouped with another scene of the same variant / with any scene
        same = sum(sum(k in keys for k in g) for res in good for g in res["groups"] if sum(k in keys for k in g) >= 2) / max(1, len(good))
        anyd = sum(k in keys for res in good for g in res["groups"] for k in g) / max(1, len(good))
        built = sum(r.get("built") == "ok" for r in ok)
        print(f"{name:10} {len(mine):>2} {built:>3}/{len(ok):<1} {sum(r['secs'] for r in mine) / max(1, len(mine)):>5.0f} {mine[0]['words_in_prompt'] if mine else 0:>6} | {avg(0):>5.1f} {avg(1):>5.1f} {avg(2):>5.1f} | {best:>4.1f} {worst:>5.1f} {same:>16.1f} {anyd:>9.1f}")
    for res in results:
        if "error" in res: print("judge error:", res["error"]); continue
        print(f"\njudge {res['rep']}: groups {res['groups']}\n  remarks: {res['remarks']}")

def part(design, label, nxt, words=110):
    i = design.find(label)
    if i < 0: return ""
    j = min([k for k in (design.find(n, i + 1) for n in nxt) if k > 0] or [len(design)])
    return " ".join(design[i + len(label):j].replace("```", "").split()[:words])

PARTS = ["DECISION:", "CANDIDATES:", "IDEA:", "BUILD:", "WAYS THROUGH:", "SIGNS:", "HINTS:", "NEXT:"]

def chain(dname, key):
    scene = json.load(open(f"{HERE}/out/{key}.json"))["scene"]
    system = open(f"{HERE}/prompts/{dname}.txt").read().strip()
    seeded = system.startswith("#seed ")
    if seeded: system = system.split("\n", 1)[1].strip()
    numbered = "CANDIDATES" in system
    player = "Capable. Opened with `id`, `ps aux` and `ls -la /etc`, and found two of the planted details within a few commands. Has said nothing about what they like."
    done, steps = [], []
    for step in range(3):
        state = "Nothing has been built beyond the scene." if not done else "Challenges so far, in order, all solved without hints:\n" + "\n".join(f"{k + 1}. {d}" for k, d in enumerate(done))
        ask = f"The scene this machine was given at the start of the run. Its premise: {scene['premise']}\n{scene['notes']}\n\nThe player:\n{player}\n\nThe machine as it stands:\n{state}"
        if numbered: ask += f"\n\nBuild candidate number {random.randint(3, 8)}."
        if seeded: ask += "\n\n" + seed_for("words")
        answer, secs = claude(system, ask, effort="high", timeout=900)
        idea = part(answer, "IDEA:", PARTS, 70); ways = part(answer, "WAYS THROUGH:", PARTS, 45)
        done.append(f"{idea} (Solved with: {ways})")
        steps.append({"secs": round(secs, 1), "answer": answer, "decision": part(answer, "DECISION:", PARTS, 50), "idea": idea, "ways": part(answer, "WAYS THROUGH:", PARTS, 90), "words": len(answer.split())})
    out = {"designer": dname, "scene": key, "premise": scene["premise"], "prompt_words": len(system.split()), "steps": steps}
    json.dump(out, open(f"{HERE}/out/chain-{dname}-{key}.json", "w"), indent=1)
    return out

CHAIN_JUDGE = """You judge how the challenges of a game played in a real Linux shell progress. Each chain below is one machine's hidden premise, then three consecutive challenges designed for the same capable player, who solved each before the next was designed.

Score each chain from 1 to 10, using the whole range and comparing the chains with each other:
- variety: do the three ask for clearly different kinds of shell work
- growth: does each grow out of the story and the one before, and does the difficulty rise
- surprise: would a seasoned Unix user not see them coming
- fair: is each solvable by reasoning from what the player can observe, not by guessing

Then group challenges, from any chains, that turn on the same central mechanism or trick.

Answer with JSON only: {"scores": {"<chain id>": [variety, growth, surprise, fair]}, "groups": [["<chain id>.<step>", "<chain id>.<step>"]], "best": ["<chain id>", "<chain id>"], "worst": ["<chain id>", "<chain id>"], "remarks": "two sentences on what the weakest chains have in common"}."""

def judge_chains(tag, dnames, reps):
    rows = [json.load(open(f)) for d in dnames for f in sorted(glob.glob(f"{HERE}/out/chain-{d}-*.json"))]
    def one(rep):
        order = rows[:]; random.Random(rep * 104729 + 3).shuffle(order)
        ids = {f"C{k + 1:02d}": r for k, r in enumerate(order)}
        body = "\n\n".join(f"## {i}\nPremise: {r['premise']}\n" + "\n".join(f"{i}.{n + 1} {st['decision']} IDEA: {st['idea']} WAYS THROUGH: {st['ways']}" for n, st in enumerate(r["steps"])) for i, r in ids.items())
        answer, _ = claude(CHAIN_JUDGE, body, model="claude-sonnet-5-5", effort="medium")
        try: verdict = json.loads(re.search(r"\{.*\}", answer, re.S).group(0))
        except Exception: return {"error": answer[:300]}
        name = lambda i: f"{ids[i[:3]]['designer']}/{ids[i[:3]]['scene']}{i[3:]}" if i[:3] in ids else i
        return {"scores": {name(i): v for i, v in verdict.get("scores", {}).items()}, "groups": [[name(i) for i in g] for g in verdict.get("groups", [])],
                "best": [name(i) for i in verdict.get("best", [])], "worst": [name(i) for i in verdict.get("worst", [])], "remarks": verdict.get("remarks", "")}
    with ThreadPoolExecutor(reps) as pool: results = [r for r in pool.map(one, range(reps))]
    json.dump(results, open(f"{HERE}/out/judgechains-{tag}.json", "w"), indent=1)
    good = [r for r in results if "scores" in r]
    print(f"{'designer':8} {'chains':>6} {'prompt':>6} {'secs/step':>9} {'words':>5} | {'variety':>7} {'growth':>6} {'surpr':>5} {'fair':>5} | {'best':>4} {'worst':>5} {'dupes':>5}")
    for d in dnames:
        mine = [r for r in rows if r["designer"] == d]
        sc = [v for res in good for k, v in res["scores"].items() if k.startswith(d + "/") and len(v) == 4]
        avg = lambda j: sum(v[j] for v in sc) / max(1, len(sc))
        cnt = lambda field: sum(k.startswith(d + "/") for res in good for k in res[field]) / max(1, len(good))
        dupes = sum(k.startswith(d + "/") for res in good for g in res["groups"] for k in g) / max(1, len(good))
        steps = [st for r in mine for st in r["steps"]]
        print(f"{d:8} {len(mine):>6} {mine[0]['prompt_words'] if mine else 0:>6} {sum(s['secs'] for s in steps) / max(1, len(steps)):>9.0f} {sum(s['words'] for s in steps) / max(1, len(steps)):>5.0f} | {avg(0):>7.1f} {avg(1):>6.1f} {avg(2):>5.1f} {avg(3):>5.1f} | {cnt('best'):>4.1f} {cnt('worst'):>5.1f} {dupes:>5.1f}")
    for res in results:
        if "error" in res: print("judge error:", res["error"]); continue
        print(f"\ngroups {res['groups']}\n  remarks: {res['remarks']}")

if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "gen":
        names, n = sys.argv[2].split(","), int(sys.argv[3])
        jobs = [(name, i) for name in names for i in range(1, n + 1)]
        with ThreadPoolExecutor(6) as pool:
            for out in pool.map(lambda job: gen_one(*job), jobs):
                s = out["scene"]
                print(f"{out['variant']}-{out['index']} #{out['number']} [{out.get('seed','')}] {out['secs']}s built={out.get('built')} | {(s or {}).get('hostname')}: {((s or {}).get('premise') or 'UNPARSED')[:150]}", flush=True)
    elif cmd == "judge":
        judge(sys.argv[2], sys.argv[3].split(","), int(sys.argv[4]) if len(sys.argv) > 4 else 2)
    elif cmd == "chain":
        jobs = [(d, k) for d in sys.argv[2].split(",") for k in sys.argv[3].split(",")]
        with ThreadPoolExecutor(6) as pool:
            for out in pool.map(lambda job: chain(*job), jobs):
                print(f"\n== {out['designer']} on {out['scene']}: {out['premise'][:110]}")
                for n, st in enumerate(out["steps"]): print(f"  {n + 1}. [{st['secs']}s, {st['words']}w] {st['idea'][:260]}", flush=True)
    elif cmd == "judgechains":
        judge_chains(sys.argv[2], sys.argv[3].split(","), int(sys.argv[4]) if len(sys.argv) > 4 else 3)
    elif cmd == "show":
        for r in load(sys.argv[2].split(",")):
            s = r["scene"] or {}
            print(f"{r['variant']}-{r['index']} #{r['number']} {r['secs']}s built={r.get('built')} | {s.get('hostname')}: {(s.get('premise') or 'UNPARSED')[:200]}")
