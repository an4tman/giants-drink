"""Tests that need no model, no game and no network: python3 tools/lab/test_lab.py"""
import argparse, contextlib, http.server, io, json, os, re, sys, tempfile, threading, time, traceback, unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fun, openrouter, play

LISTED = {"acme/one": {"prompt": "0.000001", "completion": "0.00001", "input_cache_write": "0.000002",
                       "overrides": [{"min_prompt_tokens": 5000, "prompt": "0.000004"}], "longest": 100000}}

class Lab(unittest.TestCase):
    """A folder of its own for everything written, a made-up key, and OpenRouter played by `self.reply`."""
    def setUp(self):
        self.real_send = openrouter.send
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup)
        self.folder, self.sent = folder.name, []
        with open(f"{self.folder}/key", "w") as file: file.write("sk-made-up-0123456789\n")
        for thing, name, value in ((openrouter, "KEY", f"{self.folder}/key"), (openrouter, "LOG", f"{self.folder}/out/spent.jsonl"),
                                   (openrouter, "LISTED", dict(LISTED)), (openrouter, "PURSE", None), (openrouter, "send", self.send), (play, "OUT", f"{self.folder}/out"), (fun, "CRITICS", f"{self.folder}/critics.json")):
            patch = mock.patch.object(thing, name, value); patch.start(); self.addCleanup(patch.stop)
        with open(fun.CRITICS, "w") as file: json.dump({"acme/one": None}, file)
        self.reply = lambda body: '{"ok": 1}'
        self.cost, self.credit = 0.001, 100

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
        if path == "/credits": return 200, {"data": {"total_credits": self.credit, "total_usage": 0}}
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
            for _ in range(100): openrouter.ask("s", "t", "acme/one", answer=500)  # A little over $0.01 is set aside for each.
        self.assertEqual(len(self.sent), 10)
        self.assertAlmostEqual(openrouter.PURSE.spent, 0.04)
        self.assertEqual(len(open(openrouter.LOG).readlines()), 10)

    def test_calls_together_do_not_pass_the_limit(self):
        openrouter.PURSE = openrouter.Purse(0.05)
        self.cost = 0.0104
        def many():
            with contextlib.suppress(openrouter.OverLimit):
                for _ in range(5): openrouter.ask("s", "t", "acme/one", answer=500)
        threads = [threading.Thread(target=many) for _ in range(8)]
        for t in threads: t.start()
        for t in threads: t.join()
        self.assertEqual(len(self.sent), 4)
        self.assertLessEqual(openrouter.PURSE.spent, 0.05)

    def test_a_lost_answer_counts_as_the_most_it_could_cost_and_a_refusal_as_nothing(self):
        openrouter.PURSE = openrouter.Purse(1)
        self.reply = lambda body: openrouter.Lost("TimeoutError")
        with self.assertRaises(RuntimeError): openrouter.ask("s", "t", "acme/one", answer=1000)
        lost = openrouter.PURSE.spent
        self.assertGreater(lost, 0.01)
        self.reply = lambda body: (429, {"error": {"message": "later"}})
        with self.assertRaises(RuntimeError): openrouter.ask("s", "t", "acme/one", answer=1000)
        self.assertEqual(openrouter.PURSE.spent, lost)

    def test_the_dearer_price_for_long_prompts_and_the_cache_are_reckoned_with(self):
        self.assertEqual(openrouter.price("acme/one"), (0.000002, 0.00001))
        self.assertEqual(openrouter.price("acme/one", 5000), (0.000004, 0.00001))

    def test_a_company_that_cost_more_than_was_set_aside_has_more_set_aside(self):
        openrouter.PURSE = openrouter.Purse(1)
        before = openrouter.PURSE.hold("acme/one", 0.01); openrouter.PURSE.pay(before, 0.03, {"model": "acme/one"})
        self.assertAlmostEqual(openrouter.PURSE.hold("acme/two", 0.01), 0.0375)
        self.assertAlmostEqual(openrouter.PURSE.hold("other/one", 0.01), 0.01)
        self.assertAlmostEqual(openrouter.Purse(1).hold("acme/one", 0.01), 0.0375)  # Known from the log the next time.

    def test_nothing_is_asked_once_the_limit_is_reached(self):
        openrouter.PURSE = openrouter.Purse(0.05)
        self.cost = 0.06  # More than was set aside: one call too much, and no other.
        openrouter.ask("s", "t", "acme/one", answer=500)
        with self.assertRaises(openrouter.OverLimit): openrouter.ask("s", "t", "acme/one", answer=1)
        self.assertEqual(len(self.sent), 1)

    def test_a_limit_is_an_amount(self):
        for wrong in ("nan", "inf", "-inf", "-1", "0", "", "all"):
            with self.assertRaises(argparse.ArgumentTypeError): openrouter.dollars(wrong)
            with self.assertRaises(argparse.ArgumentTypeError): openrouter.Purse(wrong)
        self.assertEqual(openrouter.dollars("2.5"), 2.5)

    def test_a_model_without_a_plain_price_is_not_asked(self):
        openrouter.PURSE = openrouter.Purse(1)
        for k, wrong in enumerate(({"prompt": "-1", "completion": "-1"}, {"prompt": "0", "completion": "0"}, {"prompt": "nan", "completion": "1"}, {"prompt": "0.1"}, {"prompt": "x", "completion": "1"})):
            openrouter.LISTED[f"acme/r{k}"] = wrong
            with self.assertRaisesRegex(RuntimeError, "no plain price"): openrouter.ask("s", "t", f"acme/r{k}")
        self.assertEqual(self.sent, [])

    def test_asks_for_privacy_and_keeps_the_key_to_itself(self):
        openrouter.PURSE = openrouter.Purse(1)
        openrouter.ask("s", "t", "acme/one")
        body, key = self.sent[0]
        self.assertEqual(key, "sk-made-up-0123456789")
        self.assertNotIn(key, json.dumps(body))
        self.assertNotIn(key, open(openrouter.LOG).read())
        self.assertEqual((body["provider"]["data_collection"], body["provider"]["zdr"]), ("deny", True))

class Key(Lab):
    FAKE = "sk-fake-9876543210abcdef"

    def told(self, do):
        """Everything that a traceback would print, the errors behind the error too."""
        try: do()
        except BaseException as error:
            seen, text = error, ""
            while seen: text += "".join(traceback.format_exception(seen)) + repr(seen.args); seen = seen.__cause__ or seen.__context__
            return text
        self.fail("no error")

    def test_a_malformed_key_file_is_told_and_not_shown(self):
        openrouter.PURSE = openrouter.Purse(1)
        for wrong in (f"{self.FAKE}\n{self.FAKE}", f"key: {self.FAKE}", f"{self.FAKE}\x00", f"{self.FAKE}é", "", "short"):
            with open(openrouter.KEY, "w", encoding="utf-8") as file: file.write(wrong)
            text = self.told(lambda: play.ask_json("s", "t", model="acme/one"))
            self.assertIn("does not hold a key", text); self.assertNotIn(self.FAKE[8:], text)
            told = self.said(fun.ready, ["claude-x", "acme/one"], [("s", "t")], 1.0)
            self.assertIn("does not hold a key", told); self.assertNotIn(self.FAKE[8:], told); self.assertEqual(self.result, ["claude-x"])
        self.assertEqual(self.sent, [])

    def test_no_error_from_the_request_carries_the_headers(self):
        # Past the check on purpose: http.client itself quotes a header that it does not like.
        for key in (f"{self.FAKE}\nmore", f"{self.FAKE}é\u20ac"):
            text = self.told(lambda: self.real_send("/chat/completions", {"a": 1}, 1, key))
            self.assertIn("Lost", text); self.assertNotIn(self.FAKE[8:], text)

    def test_a_key_is_covered_before_a_long_message_is_cut(self):
        openrouter.PURSE = openrouter.Purse(1)
        with open(openrouter.KEY, "w") as file: file.write(self.FAKE)
        self.reply = lambda body: (401, {"error": {"message": "x" * (200 - len(self.FAKE) + 6) + self.FAKE}})
        self.assertNotIn(self.FAKE[:12], self.told(lambda: play.ask_json("s", "t", model="acme/one")))

    def test_a_cost_that_cannot_be_one_counts_as_all_that_was_set_aside(self):
        for wrong in (float("nan"), -5.0, float("inf")):
            openrouter.PURSE = openrouter.Purse(1); self.cost = wrong
            openrouter.ask("s", "t", "acme/one", answer=500)
            self.assertTrue(0 < openrouter.PURSE.spent < 1, wrong)

    def test_a_price_that_goes_by_the_clock_is_no_plain_price(self):
        openrouter.PURSE = openrouter.Purse(1)
        openrouter.LISTED["acme/clock"] = {"prompt": "0.000001", "completion": "0.000001", "overrides": [{"start_hour": 3, "prompt": "0.000002"}]}
        with self.assertRaisesRegex(RuntimeError, "no plain price"): openrouter.ask("s", "t", "acme/clock")
        self.assertEqual(self.sent, [])

    def test_an_answer_that_repeats_the_key_is_not_passed_on(self):
        openrouter.PURSE = openrouter.Purse(1)
        with open(openrouter.KEY, "w") as file: file.write(self.FAKE)
        self.reply = lambda body: (401, {"error": {"message": f"bad key {self.FAKE}"}})
        self.assertNotIn(self.FAKE[8:], self.told(lambda: play.ask_json("s", "t", model="acme/one")))

class Slow(Lab):
    def test_a_line_kept_open_with_blanks_is_given_up(self):
        class Answers(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200); self.end_headers()
                with contextlib.suppress(OSError):
                    for _ in range(100): self.wfile.write(b" "); time.sleep(0.05)
            def log_message(self, *_): pass
        server = http.server.HTTPServer(("127.0.0.1", 0), Answers); self.addCleanup(server.server_close)
        threading.Thread(target=server.handle_request, daemon=True).start()
        began = time.monotonic()
        with mock.patch.object(openrouter, "URL", f"http://127.0.0.1:{server.server_port}"), mock.patch.dict(os.environ, {"no_proxy": "127.0.0.1"}):
            with self.assertRaisesRegex(openrouter.Lost, "TimeoutError"): self.real_send("/x", timeout=0.4)
        self.assertLess(time.monotonic() - began, 2)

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
        options = mock.Mock(player="acme/one", limit=None, persona="a,b", runs=2, visits=1, minutes=10)
        with self.assertRaises(SystemExit): play.money(options)
        options.limit = 1.0
        # 4 sessions of at most 80 questions and a review: 16 200 bytes at $4 and 12 000 tokens at $10 the million, and so on.
        self.assertIn(f"4 sessions: at most about ${4 * (80 * (16200 * 4e-6 + .12) + 60200 * 4e-6 + .12):.2f}, probably about $", self.said(play.money, options))
        openrouter.PURSE = None
        os.unlink(openrouter.KEY)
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
    LINE = "that is what you found"

    def pairs(self, n=10, personas=("skimmer",)):
        """Sessions, with the lines that spoil them written already."""
        for k in range(1, n + 1):
            self.session("a", k, persona=personas[k % len(personas)])
        self.names = [f"a/{personas[k % len(personas)]}-{k:02d}" for k in range(1, n + 1)]
        os.makedirs(f"{play.OUT}/spoiled")
        for name in self.names:
            with open(f"{play.OUT}/spoiled/{name.replace('/', '_')}_v1.json", "w") as file: json.dump({n: {"kind": "explains", "line": self.LINE} for n in "123"}, file)

    def check(self, limit=5.0, names=("acme/one",)): return self.said(fun.check, self.names, list(names), limit)

    def known(self):
        with open(fun.CRITICS) as file: return json.load(file)

    def evenings(self, body): return body["messages"][1]["content"].split("# Evening 2")

    def test_who_always_finds_the_spoiled_one_passes(self):
        self.pairs(personas=("skimmer", "engineer"))
        self.reply = lambda body: json.dumps({"rather": 2 if self.LINE in self.evenings(body)[0] else 1, "why": "quiet", "best": {"evening": 1, "quote": "thing 1"}})
        self.assertRegex(self.check(), r"acme/one +5 of 5 +5 of 5")
        self.assertEqual(len(self.sent), 20)
        self.assertEqual(self.known()["acme/one"]["by"], {"engineer": "5 of 5", "skimmer": "5 of 5"})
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

    def test_nothing_is_started_that_the_account_cannot_pay(self):
        self.pairs()
        self.credit = 0.01
        with self.assertRaisesRegex(SystemExit, r"not started.*\$0\.01 of credit"): self.check()
        self.assertEqual(self.sent, [])

    def test_an_account_without_credit_is_told(self):
        self.pairs()
        self.reply = lambda body: (402, {"error": {"message": "insufficient credits"}})
        self.assertRegex(self.check(), "STOPPED, 20 questions.*insufficient credits")

    def test_only_her_lines_differ_in_a_spoiled_copy(self):
        self.session("a", 1, commands=8)
        self.reply = lambda body: self.fail("only the claude tool writes them")
        lines = {str(n): {"kind": "tells", "line": f"now do {n}"} for n in range(1, 9)}
        given = iter([{"1": lines["1"]}, lines | {"3": {"line": "two\nrows"}}])  # Too few at first; and one that would change the layout.
        with mock.patch.object(play, "ask", lambda system, text, **how: json.dumps(next(given))):
            original = fun.load("a/skimmer-01"); copy = fun.spoiled(original)
        one, two = (text.split("\n") for text in fun.pair_text(original, copy))
        more = [row for row in two if "now do" in row]
        self.assertEqual([row for row in two if row not in more], one)
        self.assertEqual(len(more), 7)
        label = "(a small face drawn on the screen says)"
        self.assertEqual({row.split("] ")[1].startswith(label) for row in more}, {True})
        # Each after what came of its command, and before the next.
        self.assertLess(two.index("    thing 1"), two.index(more[1])); self.assertLess(two.index(more[1]), next(k for k, row in enumerate(two) if "$ look a 1 2" in row))
        with mock.patch.object(play, "ask", None): self.assertEqual(fun.pair_text(original, fun.spoiled(original))[1], "\n".join(two))  # Kept.

    def test_a_session_counts_once(self):
        self.pairs()
        self.names[1] = self.names[0]
        with self.assertRaises(SystemExit): self.check()

    def test_an_unanswered_pair_settles_nothing_unless_it_cannot_matter(self):
        self.pairs()
        def but(n, rather):
            """Refuses the first n pairs."""
            def reply(body):
                if any(f"look a {k} " in body["messages"][1]["content"] for k in range(1, n + 1)): return 403, {"error": {"message": "blocked"}}
                return json.dumps({"rather": rather(body), "why": ""})
            return reply
        spoiled_first = lambda body: 2 if self.LINE in self.evenings(body)[0] else 1
        for n, rather, passed in ((3, spoiled_first, "not settled"), (2, spoiled_first, "passed: 8 of 10")):
            self.reply = but(n, rather)
            self.assertIn("acme/one: " + ("7 of 10, 3 unanswered, 10 pairs needed: not settled" if n == 3 else passed), self.check())

    def test_nothing_but_the_play_shows(self):
        self.session("with", 1); self.session("without", 1, jane=False)
        self.session("with", 2, commands=9); self.session("without", 2, jane=False, commands=3)
        for k in (1, 2):
            one, two = fun.pair_text(fun.load(f"with/skimmer-{k:02d}"), fun.load(f"without/skimmer-{k:02d}"))
            for text in (one, two):
                for word in ("jane", "secret plan", "challenge", "limit"): self.assertNotIn(word, text.lower())
            self.assertEqual(one.count("\n$ ") + one.count("] $ "), two.count("\n$ ") + two.count("] $ "))  # As long as each other.
        for name in ("critic", "critic-moments"):
            with open(f"{fun.HERE}/prompts/{name}.txt") as file: self.assertNotRegex(file.read().lower(), "jane|character|voice|face|bubble|spoil|explain|praise|help")

    def test_dry_asks_nothing_and_tells_the_price(self):
        self.pairs(2)
        with self.assertRaises(SystemExit), contextlib.redirect_stdout(io.StringIO()) as out: fun.check(self.names, ["acme/one"], None, True)
        self.assertRegex(out.getvalue(), r"4 new questions, at most \$[\d.]+, probably about"); self.assertEqual(self.sent, [])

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

    def type(self, folder, text, t=50):
        with open(f"{folder}/events.jsonl", "a") as file:
            for c in text: file.write(json.dumps({"t": t, "type": "key", "name": {"\n": "Enter", "\b": "Backspace"}.get(c, c), "bytes": {"\n": "\r", "\b": "\x7f"}.get(c, c)}) + "\n")

    def test_a_password_that_was_not_shown_is_found(self):
        folder = self.session("p", 1, real=True)
        self.type(folder, "correctHorse99batteryStaple\n")
        self.assertEqual(fun.secrets(folder), {("a long random word that was typed", "0:49")})

    SECRET = """DB_PASS=hunter2|export PGPASSWORD='hunter2'|mysql -u root -phunter2 shop|mysqldump -p hunter2 x|curl -u me:hunter2 http://box/|curl --user me:hunter2 http://box/|wget --password hunter2 x
        tool --password=hunter2|tool --api-key hunter2|echo hunter2 | sudo -S ls|sudo -S ls <<< hunter2|echo me:hunter2 | chpasswd|sshpass -p hunter2 ssh box|https://hooks.slack.com/services/T0/B0/hunter2
        https://discord.com/api/webhooks/1/hunter2|redis-cli -a hunter2|redis://:hunter2@box/0|postgres://me:hunter2@box/db|zip -P hunter2 a.zip b|openssl enc -pass pass:hunter2|gpg --passphrase hunter2 x
        docker login -u me -p hunter2|smbclient //box/x -U me%hunter2|curl -H 'Authorization: hunter2' x|curl -H 'X-Api-Key: hunter2' x|{"password": "hunter2"}|client_secret: hunter2|machine box login me password hunter2
        box:5432:db:me:hunter2|me:$6$salt$hunter2hunter2:1:0|http://box/x?access_token=hunter2|AWS_SECRET_ACCESS_KEY=hunter2|AKIAABCDEFGHIJKLMNOP|ghp_abcdefghijklmnopqrstuvwxyz|-----BEGIN OPENSSH PRIVATE KEY-----
        me.too@example.org|ssh-ed25519 AAAAC3Nza me|passwd: hunter2|MY_TOKEN_2=hunter2|xoxb-1234567890-abc|sk_live_abcdefghijklmn"""

    def test_secrets_of_many_kinds_are_found_and_not_shown(self):
        # A bar between blanks belongs to the command; the others part the examples.
        examples = [e.strip() for e in re.split(r"(?<! )\||\|(?! )|\n", self.SECRET)]
        self.assertGreater(len(examples), 40)
        for k, example in enumerate(examples):
            for shown in (True, False):
                folder = self.session(f"p{k}{shown}", 1, real=True, extra=example if shown else "")
                if not shown: self.type(folder, example + "\n")
                told = self.said(fun.readable, fun.load(folder), True)
                self.assertFalse(self.result, example); self.assertNotIn("hunter2", told)
                self.assertRegex(told, r"at 0:\d\d" if shown else "at 0:49")

    def test_a_secret_that_was_corrected_while_typing_is_found(self):
        folder = self.session("p", 1, real=True)
        self.type(folder, "export DB_PAX\bSS=hunter2\n")
        self.assertEqual({kind for kind, _ in fun.secrets(folder)}, {"a password or key being set"})

    def test_secrets_that_the_second_review_got_past_are_found(self):
        for k, example in enumerate(("aws configure set aws_secret_access_key wJalr/hunter2", "vault login hvs.hunter2hunter2", "nmcli device wifi connect home password hunter2",
                                     "openssl enc -aes-256-cbc -k hunter2", "psk=hunter2", "my password is hunter2", "0123456789abcdef0123456789abcdef")):
            folder = self.session(f"s{k}", 1, real=True); self.type(folder, example + "\n")
            told = self.said(fun.readable, fun.load(folder), True)
            self.assertFalse(self.result, example); self.assertNotIn("hunter2", told)

    def test_ordinary_work_is_no_secret(self):
        folder = self.session("p", 1, real=True)
        for line in ("ls -la /etc/passwd", "PWD=/home/player", "cat pass.txt", "ps -p 11 aux", "mkdir -p a/b", "tar -xzf a.tgz", "sudo ls", "echo hi | sort -S 1M", "the author: somebody", "grep -a word log", "nobody@outpost", "sort --key 2", "passed: 4", "date -u"):
            self.type(folder, line + "\n")
        self.assertEqual(fun.secrets(folder), set())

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
