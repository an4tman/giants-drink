"""Tests that need no model, no game and no network: python3 tools/lab/test_lab.py"""
import contextlib, io, json, os, sys, tempfile, threading, unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import openrouter, play

LISTED = {"acme/one": {"prompt": "0.000001", "completion": "0.00001", "input_cache_write": "0.000002",
                       "overrides": [{"min_prompt_tokens": 5000, "prompt": "0.000004"}]}}

class Lab(unittest.TestCase):
    """A folder of its own for everything written, a made-up key, and OpenRouter played by `self.reply`."""
    def setUp(self):
        folder = tempfile.TemporaryDirectory(); self.addCleanup(folder.cleanup)
        self.folder, self.sent = folder.name, []
        with open(f"{self.folder}/key", "w") as file: file.write("sk-made-up\n")
        for thing, name, value in ((openrouter, "KEY", f"{self.folder}/key"), (openrouter, "LOG", f"{self.folder}/out/spent.jsonl"),
                                   (openrouter, "LISTED", dict(LISTED)), (openrouter, "PURSE", None), (openrouter, "send", self.send), (play, "OUT", f"{self.folder}/out")):
            patch = mock.patch.object(thing, name, value); patch.start(); self.addCleanup(patch.stop)
        self.reply = lambda body: '{"ok": 1}'
        self.cost = 0.001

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

    def test_such_a_player_needs_a_limit_and_a_key_and_ours_needs_neither(self):
        options = mock.Mock(player="acme/one", limit=None)
        with self.assertRaises(SystemExit): play.money(options)
        os.unlink(openrouter.KEY)
        options.limit = 1.0
        with self.assertRaises(SystemExit): play.money(options)
        play.money(mock.Mock(player=play.MODEL, limit=None))
        self.assertIsNone(openrouter.PURSE)

if __name__ == "__main__": unittest.main(warnings="ignore")
