"""Other companies' models, through OpenRouter. Every call is counted against a limit in dollars.

A model named with a `/` (openai/..., google/...) is asked here; a plain name is the local claude
tool's. The key is read from KEY for each call and goes nowhere but into its header. Only providers
that neither keep nor train on what they are sent are used, at no more than the listed price."""
import argparse, json, math, os, re, threading, time, urllib.error, urllib.request

KEY = os.path.expanduser("~/.config/giants-drink/openrouter.key")
URL = "https://openrouter.ai/api/v1"
LOG = os.path.join(os.path.dirname(os.path.abspath(__file__)), "out/play/spent.jsonl")
ANSWER = 6000  # The most tokens an answer may take, thinking included.
# Some do not count thinking against that: xAI wrote 11,792 (2026-12-28). So this many times as much is set aside.
BEYOND = 2

LIMITS = """A call is made only while what is set aside for it fits under the limit: a token for every byte sent and twice the
answer asked for, more for a company whose calls have cost more than that. What the answers say they cost is what counts.
A provider that ignored the cap on its answer altogether could still pass the limit, by one call for each under way
(two at most for critics, --jobs for players). The most this could add is printed for each model before it starts."""

class OverLimit(Exception):
    """May not be asked. Not a RuntimeError: asking again does not help."""

class NoKey(OverLimit): pass

class Lost(RuntimeError):
    """No answer came. Only the kind of trouble is told, never its text."""

class Refused(RuntimeError):
    """The same question would get the same non-answer, and cost as much again."""

def the_key():
    try:
        with open(KEY, encoding="utf-8", errors="replace") as file: key = file.read().strip()
    except OSError: key = None
    if key is None: raise NoKey(f"no key in {KEY}")
    if not re.fullmatch(r"[!-~]{16,}", key): raise NoKey(f"{KEY} does not hold a key: one word on one line")
    return key

class Same(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_): return None  # The key goes to nobody else.

def send(path, body=None, timeout=60, key=None):
    """One request. Returns (status, answer), or raises Lost."""
    headers = {"Content-Type": "application/json", "User-Agent": "http-client/1.0"} | ({"Authorization": "Bearer " + key} if key else {})
    lost, until = None, time.monotonic() + timeout
    try:
        request = urllib.request.Request(URL + path, json.dumps(body).encode() if body else None, headers)
        try:
            with urllib.request.build_opener(Same).open(request, timeout=timeout) as answer:
                # OpenRouter sends blanks to keep a slow answer's line open, so that no single wait is ever long.
                status, raw = answer.status, b""
                while part := answer.read1(65536):
                    raw += part
                    if time.monotonic() > until: raise TimeoutError
        except urllib.error.HTTPError as error: status, raw = error.code, error.read()
    except Exception as error: lost = type(error).__name__
    # Outside of the except, so that the first one, whose text can quote the headers, does not hang on to this one.
    if lost: raise Lost(lost)
    try: return status, json.loads(raw)
    except ValueError: return status, {"error": {"message": "an answer that is not JSON"}}

# ---- What it costs ------------------------------------------------------------------------------

LISTED = {}
def listed(model):
    if not LISTED:
        status, answer = send("/models")
        if status != 200: raise RuntimeError(f"OpenRouter's list of models: {status}")
        for m in answer["data"]: LISTED[m["id"]] = m["pricing"] | {"longest": (m.get("top_provider") or {}).get("max_completion_tokens") or m.get("context_length")}
    if model not in LISTED: raise RuntimeError(f"OpenRouter has no model {model}")
    return LISTED[model]

def price(model, size=0):
    """Dollars per token of prompt and of answer for a prompt of at most `size` tokens, as listed today."""
    given = listed(model)
    for more in given.get("overrides", []):
        # Another condition than the prompt's size, such as the time of day, is not one we can hold a price to.
        if "min_prompt_tokens" not in more: raise RuntimeError(f"{model} has no plain price, so it cannot be kept to a limit")
        if size >= more["min_prompt_tokens"]: given = given | more
    try: into, out, cached = (float(given.get(k) or 0) for k in ("prompt", "completion", "input_cache_write"))
    except (TypeError, ValueError): into = out = cached = 0.0
    # A router's price is -1: it depends on whom it picks. Without a price there is no limit.
    if not all(math.isfinite(p) and p > 0 for p in (into, out)): raise RuntimeError(f"{model} has no plain price, so it cannot be kept to a limit")
    # Some charge more than the plain price for a prompt that they put in their cache.
    return max(into, cached), out

def most(model, text, answer=ANSWER):
    """What is set aside for a call: no token is shorter than a byte, and an answer may be BEYOND the cap."""
    size = len(text.encode()) + 200
    into, out = price(model, size)
    return size * into + answer * BEYOND * out

def likely(model, size, answer):
    """What it will probably cost, for telling only: about three bytes to a token, and answers as long as this model's
    have been, or as long as `answer`."""
    into, out = price(model)
    past = [row["out"] for row in past_calls() if row["model"] == model and row.get("out")]
    if len(past) > 4: answer = max(answer / 4, sum(past) / len(past))
    return size / 3 * into + answer * out

def overshoot(model):
    """What one call can cost over what was set aside, if nothing held its answer back but the model's own limit."""
    return max(0.0, (float(listed(model)["longest"] or 0) - ANSWER * BEYOND) * price(model)[1])

def credit():
    """What is left on the account, which others may use too; None if OpenRouter does not say."""
    try:
        status, answer = send("/credits", key=the_key())
        return answer["data"]["total_credits"] - answer["data"]["total_usage"] if status == 200 else None
    except (RuntimeError, KeyError, TypeError): return None

def afford(usual):
    """Ends the program when the account would run dry before the work is done: half of it is money for nothing."""
    left = credit()
    if left is not None and left < usual: raise SystemExit(f"not started: this takes about ${usual:.2f} and the account has ${left:.2f} of credit left")

def dollars(text):
    """A limit from the command line."""
    try: amount = float(text)
    except ValueError: amount = 0.0
    if not (math.isfinite(amount) and amount > 0): raise argparse.ArgumentTypeError("a limit is an amount of dollars above 0")
    return amount

def past_calls():
    try:
        with open(LOG) as file: return [json.loads(line) for line in file]
    except (OSError, ValueError): return []

def company(model): return model.split("/")[0]

class Purse:
    """What may be spent. Each call sets something aside before it is made, so that calls made at the same time
    cannot pass the limit together."""
    def __init__(self, limit):
        self.limit, self.spent, self.held, self.calls, self.empty, self.change = dollars(limit), 0.0, 0.0, 0, False, threading.Condition()
        self.worst = {}  # By company, the most a call has cost for each dollar set aside for it.
        for row in past_calls(): self.learn(row["model"], row.get("held"), row["cost"])

    def learn(self, model, held, cost):
        if held: self.worst[company(model)] = max(self.worst.get(company(model), 0), cost / held)

    def hold(self, model, amount):
        """Sets aside, and returns how much: more than asked for where that has been too little before."""
        with self.change:
            amount *= max(1, 1.25 * self.worst.get(company(model), 0))
            while self.spent + self.held + amount > self.limit:
                if not self.held or self.spent >= self.limit:
                    self.empty = True
                    raise OverLimit(f"the limit of ${self.limit:.2f}: ${self.spent:.4f} is spent and the next call could cost ${amount:.4f}")
                self.change.wait()  # The calls under way mostly cost less than was set aside for them.
            self.held += amount
            return amount

    def pay(self, held, cost, about):
        with self.change:
            self.held = max(0.0, self.held - held)
            if self.held < 1e-9: self.held = 0.0
            self.spent += cost; self.calls += 1
            self.learn(about["model"], held, cost)
            self.change.notify_all()
            os.makedirs(os.path.dirname(LOG), exist_ok=True)
            with open(LOG, "a") as file: file.write(json.dumps(about | {"cost": cost, "held": round(held, 6)}) + "\n")

    def told(self): return f"spent ${self.spent:.4f} of ${self.limit:.2f} in {self.calls} calls (log: {os.path.relpath(LOG)})"

PURSE = None  # Set by a program that was given a limit.

# ---- Asking -------------------------------------------------------------------------------------

def ask(system, text, model, effort="low", timeout=120, answer=ANSWER):
    """One question. Raises RuntimeError when there is no answer to be had (Refused: nor will there be), OverLimit when it may not be asked."""
    if PURSE is None: raise OverLimit(f"{model} costs money and no limit was given")
    key = the_key()
    out, given = price(model)[1], listed(model)
    body = {"model": model, "max_tokens": answer, "reasoning": {"effort": effort, "exclude": True},
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": text}],
            "provider": {"data_collection": "deny", "zdr": True, "max_price": {"prompt": float(given["prompt"]) * 1e6, "completion": out * 1e6}}}
    held = PURSE.hold(model, most(model, system + text, answer))
    # Until something else is known, the call has cost all that was set aside.
    cost, about = held, {"at": time.strftime("%F %T"), "model": model, "end": "no answer"}
    try:
        status, said = send("/chat/completions", body, timeout, key)
        used, problem = said.get("usage") or {}, said.get("error") or ((said.get("choices") or [{}])[0].get("error"))
        told = float(used["cost"]) if used.get("cost") is not None else None
        # A cost that cannot be one leaves what was set aside as spent.
        if told is not None: cost = told if math.isfinite(told) and told >= 0 else held
        elif status in (400, 401, 402, 403, 404, 429, 503): cost = 0.0  # Refused before any work was done.
        about |= {"end": status, "provider": said.get("provider"), "in": used.get("prompt_tokens"), "out": used.get("completion_tokens")}
    except Lost as error: raise Lost(f"{model}: {error}") from None
    finally: PURSE.pay(held, cost, about)
    message = str((problem or {}).get("message")).replace(key, "(the key)")[:200]
    if status == 402:  # The account's credit, not our limit; calls under way at the same time count against it.
        PURSE.empty = True
        raise OverLimit(f"OpenRouter: {message}")
    if problem or status != 200: raise (Refused if status in (400, 401, 403, 404) else RuntimeError)(f"{model}: {status} {message}")
    choice = said["choices"][0]
    if not choice["message"].get("content"): raise (Refused if choice.get("finish_reason") == "length" else RuntimeError)(f"{model}: an empty answer ({choice.get('finish_reason')})")
    return choice["message"]["content"]
