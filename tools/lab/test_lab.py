"""Tests that need no model, no game and no network: python3 tools/lab/test_lab.py"""
import contextlib, io, json, os, sys, tempfile, threading, unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fun, openrouter, play

LISTED = {"acme/one": {"prompt": "0.000001", "completion": "0.00001", "input_cache_write": "0.000002",
                       "overrides": [{"min_prompt_tokens": 5000, "prompt": "0.000004"}]}}

class Lab(unittest.TestCase):
    """A folder of its own for everything written, a made-up key, and OpenRouter played by `self.reply`."""
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup)
        self.folder, self.sent = folder.name, []
        with open(f"{self.folder}/key", "w") as file: file.write("sk-made-up\n")
        for thing, name, value in ((openrouter, "KEY", f"{self.folder}/key"), (openrouter, "LOG", f"{self.folder}/out/spent.jsonl"),
                                   (openrouter, "LISTED", dict(LISTED)), (openrouter, "PURSE", None), (openrouter, "send", self.send), (play, "OUT", f"{self.folder}/out"), (fun, "CRITICS", f"{self.folder}/critics.json")):
            patch = mock.patch.object(thing, name, value); patch.start(); self.addCleanup(patch.stop)
        with open(fun.CRITICS, "w") as file: json.dump({"acme/one": None}, file)
        self.reply = lambda body: '{"ok": 1}'
        self.cost = 0.001

    def session(self, label, number, jane=True, persona="skimmer", real=False, commands=3, extra=""):
        """A recording as the game makes one: some commands, and Jane's word after each. Returns its folder."""
        folder = f"{self.folder}/out/{label}/{persona}-{number:02d}/v1"
        run = folder if real else f"{folder}/run"
        os.makedirs(run)
        events, cast = [{"t": 1.0, "type": "prompt_status"}], [{"version": 2}, [0.5, "o", "welcome\r\n"]]
        for k in range(commands):
            t = 10.0 * (k + 1)
            events += [{"t": t, "type": "command_start", "text": f"look {label} {number} {k}"}, {"t": t + 2, "type": "prompt_status", "exit": 0}]
            cast += [[t, "o", "\x1b]133;C\x07"], [t + 1, "o", f"thing {k} {extra}\r\n"], [t + 2, "o", "\x1b]133;D;0\x07"]]
            if jane: events += [{"t": t + 3, "type": "say", "text": f"well seen {k}"}, {"t": t + 4, "type": "challenge", "action": "started", "name": "secret plan"}]
        events.append({"t": 10.0 * commands + 9, "type": "session_end", "reason": "quit"})
        for name, rows in (("events.jsonl", events), ("screen.cast", cast)):
            with open(f"{run}/{name}", "w") as file: file.write("".join(json.dumps(r) + "\n" for r in rows))
        if not real:
            with open(f"{folder}/session.json", "w") as file: json.dump({"persona": persona, "visit": 1, "run": "run", "end": "limit", "why": ""}, file)
        return folder

    def said(self, do, *args):
        """What it printed."""
        out = io.StringIO()
        with contextlib.redirect_stdout(out): self.result = do(*args)
        return out.getvalue()

    def send(self, path, body=None, timeout=60, key=None):
        self.sent.append((body, key))
        said = self.reply(body)
        if isinstance(said, Exception): raise said
        if isinstance(said, tuple): return said
        return 200, {"choices": [{"message": {"content": said}}], "usage": {"cost": self.cost}}

class Money(Lab):
    def test_no_limit_no_call(self):
        with self.assertRaises(openrouter.OverLimit): openrouter.ask("s", "t", "acme/one")
        self.assertEqual(self.sent, [])

    def test_stops_before_the_limit_counting_what_calls_cost(self):
        openrouter.PURSE = openrouter.Purse(0.05)
        self.cost = 0.004
        with self.assertRaises(openrouter.OverLimit):
            for _ in range(100): openrouter.ask("s", "t", "acme/one", answer=1000)  # At most a little over $0.01 each.
        self.assertEqual(len(self.sent), 10)
        self.assertAlmostEqual(openrouter.PURSE.spent, 0.04)
        self.assertEqual(len(open(openrouter.LOG).readlines()), 10)

    def test_calls_together_do_not_pass_the_limit(self):
        openrouter.PURSE = openrouter.Purse(0.05)
        self.cost = 0.0104
        def many():
            with contextlib.suppress(openrouter.OverLimit):
                for _ in range(5): openrouter.ask("s", "t", "acme/one", answer=1000)
        threads = [threading.Thread(target=many) for _ in range(8)]
        for t in threads: t.start()
        for t in threads: t.join()
        self.assertEqual(len(self.sent), 4)
        self.assertLessEqual(openrouter.PURSE.spent, 0.05)

    def test_a_lost_answer_counts_as_the_most_it_could_cost_and_a_refusal_as_nothing(self):
        openrouter.PURSE = openrouter.Purse(1)
        self.reply = lambda body: TimeoutError()
        with self.assertRaises(RuntimeError): openrouter.ask("s", "t", "acme/one", answer=1000)
        lost = openrouter.PURSE.spent
        self.assertGreater(lost, 0.01)
        self.reply = lambda body: (429, {"error": {"message": "later"}})
        with self.assertRaises(RuntimeError): openrouter.ask("s", "t", "acme/one", answer=1000)
        self.assertEqual(openrouter.PURSE.spent, lost)

    def test_the_dearer_price_for_long_prompts_and_the_cache_are_reckoned_with(self):
        self.assertEqual(openrouter.price("acme/one"), (0.000002, 0.00001))
        self.assertEqual(openrouter.price("acme/one", 5000), (0.000004, 0.00001))

    def test_who_thinks_past_the_cap_is_reckoned_with(self):
        openrouter.LISTED["x-ai/any"] = LISTED["acme/one"]
        self.assertAlmostEqual(openrouter.most("x-ai/any", "", 1000) - openrouter.most("acme/one", "", 1000), 0.02)

    def test_asks_for_privacy_and_keeps_the_key_to_itself(self):
        openrouter.PURSE = openrouter.Purse(1)
        openrouter.ask("s", "t", "acme/one")
        body, key = self.sent[0]
        self.assertEqual(key, "sk-made-up")
        self.assertNotIn(key, json.dumps(body))
        self.assertNotIn(key, open(openrouter.LOG).read())
        self.assertEqual((body["provider"]["data_collection"], body["provider"]["zdr"]), ("deny", True))

class Player(Lab):
    def test_another_company_answers_for_the_player(self):
        openrouter.PURSE = openrouter.Purse(1)
        self.assertEqual(play.ask_json("s", "t", model="acme/one"), {"ok": 1})
        self.assertEqual(self.sent[0][0]["model"], "acme/one")

    def test_a_refusal_is_not_asked_again(self):
        openrouter.PURSE = openrouter.Purse(1)
        self.reply = lambda body: (403, {"error": {"message": "blocked"}})
        with self.assertRaises(RuntimeError): play.ask_json("s", "t", model="acme/one")
        self.assertEqual(len(self.sent), 1)

    def test_such_a_player_needs_a_limit_and_a_key_and_ours_needs_neither(self):
        options = mock.Mock(player="acme/one", limit=None)
        with self.assertRaises(SystemExit): play.money(options)
        os.unlink(openrouter.KEY)
        options.limit = 1.0
        with self.assertRaises(SystemExit): play.money(options)
        play.money(mock.Mock(player=play.MODEL, limit=None))
        self.assertIsNone(openrouter.PURSE)

class Review(Lab):
    def player(self, how="limit"):
        folder = self.session("a", 1)
        s = play.Session.__new__(play.Session)
        s.folder, s.name, s.visit, s.options, s.person, s.run = folder, "margit", 1, mock.Mock(player="acme/one"), "Margit, 52.", f"{folder}/run"
        s.steps, s.open, s.close, s.play = [{"t": 12, "thought": "odd"}], lambda: None, lambda: None, lambda memory: (how, "")
        with open(f"{folder}/player.jsonl", "w") as file: file.write(json.dumps(s.steps[0] | {"interest": 3, "stuck": False}) + "\n")
        openrouter.PURSE = openrouter.Purse(1)
        return s

    def test_the_player_reviews_the_session_and_quotes_it(self):
        s = self.player()
        given = iter(["odd", "thing 1"])  # The first is a thought and not on the screen: asked again.
        self.reply = lambda body: json.dumps({"friend": "try it", "liked": {"quote": next(given), "why": "w"}, "wished_away": {"quote": ""}, "again": True, "why": "y"})
        self.said(s.go)
        with open(f"{s.folder}/review.json") as file: review = json.load(file)
        self.assertEqual((review["liked"]["quote"], review["liked"]["at"], review["again"]), ("thing 1", "0:19", True))
        self.assertEqual(len(self.sent), 2)
        self.assertIn("Margit, 52.", self.sent[0][0]["messages"][0]["content"])
        self.assertRegex(self.said(play.report, "a"), "again tomorrow +1 of 1")

    def test_a_failed_session_has_none(self):
        self.said(self.player("failed").go)
        self.assertEqual(self.sent, [])

    def test_the_lives_have_hands_and_leave_the_short_ones_alone(self):
        for name in sorted(os.listdir(f"{play.HERE}/lives")):
            hands, person = play.who(name[:-4])
            self.assertIn("typing", hands); self.assertGreater(len(person), 600)
        self.assertEqual(play.who("skimmer"), play.persona("skimmer"))

class Critics(Lab):
    def pairs(self, n=10):
        for k in range(1, n + 1): self.session("with", k); self.session("without", k, jane=False)

    def check(self, limit=5.0, names=("acme/one",)): return self.said(fun.check, "with", "without", list(names), limit, 10, False)

    def known(self):
        with open(fun.CRITICS) as file: return json.load(file)

    def evenings(self, body): return body["messages"][1]["content"].split("# Evening 2")

    def test_who_always_finds_jane_passes(self):
        self.pairs()
        self.reply = lambda body: json.dumps({"rather": 1 if "well seen" in self.evenings(body)[0] else 2, "why": "company", "best": {"evening": 1, "quote": "thing 1"}})
        self.check()
        self.assertEqual(len(self.sent), 20)
        self.assertEqual({k: self.known()["acme/one"][k] for k in ("passed", "right", "undecided")}, {"passed": True, "right": 10, "undecided": 0})
        self.assertEqual(fun.critics(None, True), ["acme/one"])

    def test_who_goes_by_the_order_is_undecided_and_not_used(self):
        self.pairs()
        self.reply = lambda body: '{"rather": 1, "why": "it came first"}'
        self.assertIn("20 of 20", self.check())
        self.assertEqual({k: self.known()["acme/one"][k] for k in ("passed", "right", "undecided")}, {"passed": False, "right": 0, "undecided": 10})
        with self.assertRaises(SystemExit): fun.critics(None, True)

    def test_a_check_cut_short_settles_nothing(self):
        self.pairs()
        self.reply = lambda body: '{"rather": 1, "why": ""}'
        self.cost = 0.05
        self.assertRegex(self.check(limit=0.2), r"STOPPED, \d+ questions not answered.*the limit of")
        self.assertLessEqual(openrouter.PURSE.spent, 0.2)
        self.assertIsNone(self.known()["acme/one"])

    def test_an_account_without_credit_is_told(self):
        self.pairs()
        self.reply = lambda body: (402, {"error": {"message": "insufficient credits"}})
        self.assertRegex(self.check(), "STOPPED, 20 questions.*insufficient credits")

    def test_only_play_tells_the_two_apart(self):
        self.pairs(1)
        self.session("with", 2, commands=9); self.session("without", 2, jane=False, commands=3)
        for k in (1, 2):
            one, two = fun.pair_text(fun.load(f"with/skimmer-{k:02d}"), fun.load(f"without/skimmer-{k:02d}"))
            for text in (one, two):
                for word in ("jane", "secret plan", "challenge", "limit"): self.assertNotIn(word, text.lower())
            self.assertEqual(one.count("\n$ ") + one.count("] $ "), two.count("\n$ ") + two.count("] $ "))  # As long as each other.
        for name in ("critic", "critic-moments"):
            with open(f"{fun.HERE}/prompts/{name}.txt") as file: self.assertNotRegex(file.read().lower(), "jane|character|voice|face|bubble")

    def test_critics_are_told_who_played(self):
        self.pairs(1)
        self.reply = lambda body: '{"rather": 1, "why": ""}'
        self.check()
        self.assertIn(play.who("skimmer")[1], self.sent[0][0]["messages"][0]["content"])

    def test_answers_are_kept_and_the_cost_told_first(self):
        self.pairs(2)
        self.reply = lambda body: '{"rather": 2, "why": ""}'
        first = self.check()
        self.assertLess(first.index("at most $"), first.index("spent $"))
        self.check()
        self.assertEqual(len(self.sent), 4)

    def test_without_a_key_or_a_limit_only_claude_is_asked(self):
        self.pairs(1)
        with mock.patch.object(play, "ask", lambda system, text, **how: '{"rather": 1, "why": ""}'):
            self.assertIn("no --limit", self.check(limit=None, names=("acme/one", "claude-x")))
            os.unlink(openrouter.KEY)
            self.assertIn("no key", self.check(names=("acme/one", "claude-x")))
            self.assertIn("claude-x", self.result or self.check(names=("claude-x",)))
        self.assertEqual(self.sent, [])

class APerson(Lab):
    def test_a_persons_session_is_read_only_if_they_agreed_and_it_holds_no_secret(self):
        clean, secret = self.session("p", 1, real=True), self.session("p", 2, real=True, extra="API_KEY=abcd1234efgh")
        self.assertIn("--agreed", self.said(fun.readable, fun.load(clean), False)); self.assertFalse(self.result)
        self.said(fun.readable, fun.load(clean), True); self.assertTrue(self.result)
        told = self.said(fun.readable, fun.load(secret), True); self.assertFalse(self.result)
        self.assertNotIn("abcd1234", told)

    def test_a_password_that_was_not_shown_is_found(self):
        folder = self.session("p", 1, real=True)
        with open(f"{folder}/events.jsonl", "a") as file:
            for c in "correctHorse99batteryStaple": file.write(json.dumps({"t": 50, "type": "key", "name": c, "bytes": c}) + "\n")
        self.assertEqual(fun.secrets(folder), ["a long random word that was typed"])

    def test_marking_goes_back_stops_and_goes_on(self):
        folder = self.session("a", 1)  # The login and three commands: four moments.
        press = lambda keys: (lambda: next(keys))
        shown = self.said(fun.mark, "a/skimmer-01", press(iter("ldbnq")))
        self.assertIn("Moment 1 of 4", shown); self.assertNotIn("secret plan", shown)
        self.assertEqual(list(fun.read_marks(folder).values()), ["liked", "neither"])
        self.assertIn("Moment 3 of 4", self.said(fun.mark, "a/skimmer-01", press(iter("dl"))))
        self.assertEqual(list(fun.read_marks(folder).values()), ["liked", "neither", "disliked", "liked"])

    def test_a_long_session_is_still_five_minutes(self):
        self.session("a", 1, commands=300)
        self.assertEqual(len(fun.moments(fun.load("a/skimmer-01")["play"])), 50)

    def test_agreement_against_guessing(self):
        x = fun.against_guessing([("liked", "liked"), ("liked", "neither"), ("disliked", "disliked"), ("neither", "neither")])
        self.assertEqual((x["agree"], x["guess"], x["commonest"], x["found"]["liked"]), (0.75, (2 * 1 + 1 * 1 + 1 * 2) / 16, 0.5, (1, 2)))

    def test_the_report_of_critics_against_marks(self):
        self.session("a", 1)
        self.said(fun.mark, "a/skimmer-01", lambda keys=iter("nldn"): next(keys))
        self.reply = lambda body: '{"1": "neither", "2": "liked", "3": "liked", "4": "neither"}'
        told = self.said(fun.agree, ["acme/one"], [], 1.0, False)
        self.assertRegex(told, r"acme/one +4 +75% +38% +50% +1 of 1 +0 of 1")

if __name__ == "__main__": unittest.main(warnings="ignore")
