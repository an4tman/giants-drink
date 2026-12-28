"""Other companies' models, through OpenRouter. Every call is counted against a limit in dollars.

A model named with a `/` (openai/..., google/...) is asked here; a plain name is the local claude
tool's. The key is read from KEY for each call and goes nowhere but into its header. Only providers
that neither keep nor train on what they are sent are used, at no more than the listed price."""
import http.client, json, os, threading, time, urllib.error, urllib.request

KEY = os.path.expanduser("~/.config/giants-drink/openrouter.key")
URL = "https://openrouter.ai/api/v1"
LOG = os.path.join(os.path.dirname(os.path.abspath(__file__)), "out/play/spent.jsonl")

ANSWER = 6000  # The most tokens an answer may take, thinking included.

# xAI does not count thinking against that: 11,792 were written where 6,000 were allowed (2026-12-28).
BEYOND = {"x-ai/": 3}

class OverLimit(Exception):
    """Not a RuntimeError: asking again does not help."""

class Refused(RuntimeError):
    """The same question would get the same non-answer, and cost as much again."""

class Same(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_): return None  # The key goes to nobody else.

def send(path, body=None, timeout=60, key=None):
    """One request. Returns (status, answer); raises OSError when there was no answer."""
    headers = {"Content-Type": "application/json", "User-Agent": "http-client/1.0"} | ({"Authorization": "Bearer " + key} if key else {})
    request = urllib.request.Request(URL + path, json.dumps(body).encode() if body else None, headers)
    try:
        with urllib.request.build_opener(Same).open(request, timeout=timeout) as answer: status, raw = answer.status, answer.read()
    except urllib.error.HTTPError as error: status, raw = error.code, error.read()
    try: return status, json.loads(raw)
    except ValueError: return status, {"error": {"message": "an answer that is not JSON"}}

def have_key(): return os.path.exists(KEY)

LISTED = {}
def price(model, size=0):
    """Dollars per token of prompt and of answer for a prompt of at most `size` tokens, as listed today."""
    if not LISTED:
        status, answer = send("/models")
        if status != 200: raise RuntimeError(f"OpenRouter's list of models: {status}")
        LISTED.update((m["id"], m["pricing"]) for m in answer["data"])
    if model not in LISTED: raise RuntimeError(f"OpenRouter has no model {model}")
    given = LISTED[model]
    for more in given.get("overrides", []):
        if size >= more["min_prompt_tokens"]: given = given | more
    # Some charge more than the plain price for a prompt that they put in their cache.
    return max(float(given["prompt"]), float(given.get("input_cache_write", 0))), float(given["completion"])

def most(model, text, answer=ANSWER):
    """What a call can cost at most: no token is shorter than a byte."""
    answer *= next((more for company, more in BEYOND.items() if model.startswith(company)), 1)
    size = len(text.encode()) + 200
    into, out = price(model, size)
    return size * into + answer * out

class Purse:
    """What may be spent. Each call sets aside the most it can cost before it is made, so that calls made
    at the same time cannot pass the limit together."""
    def __init__(self, limit): self.limit, self.spent, self.held, self.calls, self.empty, self.change = limit, 0.0, 0.0, 0, False, threading.Condition()

    def hold(self, amount):
        with self.change:
            while self.spent + self.held + amount > self.limit:
                if not self.held:
                    self.empty = True
                    raise OverLimit(f"the limit of ${self.limit:.2f}: ${self.spent:.4f} is spent and the next call could cost ${amount:.4f}")
                self.change.wait()  # The calls under way mostly cost less than was set aside for them.
            self.held += amount

    def pay(self, held, cost, about):
        with self.change:
            self.held = max(0.0, self.held - held)
            if self.held < 1e-9: self.held = 0.0
            self.spent += cost; self.calls += 1
            self.change.notify_all()
            os.makedirs(os.path.dirname(LOG), exist_ok=True)
            with open(LOG, "a") as file: file.write(json.dumps(about | {"cost": cost}) + "\n")

    def told(self): return f"spent ${self.spent:.4f} of ${self.limit:.2f} in {self.calls} calls (log: {os.path.relpath(LOG)})"

PURSE = None  # Set by a program that was given a limit.

def ask(system, text, model, effort="low", timeout=120, answer=ANSWER):
    """One question. Raises RuntimeError when there is no answer to be had (Refused: nor will there be), OverLimit when it may not be asked."""
    if PURSE is None: raise OverLimit(f"{model} costs money and no limit was given")
    try: key = open(KEY).read().strip()
    except OSError: raise OverLimit(f"{model} needs an OpenRouter key in {KEY}") from None
    into, out = price(model)
    listed = LISTED[model]
    body = {"model": model, "max_tokens": answer, "reasoning": {"effort": effort, "exclude": True},
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": text}],
            "provider": {"data_collection": "deny", "zdr": True, "max_price": {"prompt": float(listed["prompt"]) * 1e6, "completion": out * 1e6}}}
    held = most(model, system + text, answer)
    PURSE.hold(held)
    # Until something else is known, the call has cost all it could.
    cost, about = held, {"at": time.strftime("%F %T"), "model": model, "end": "no answer"}
    try:
        status, said = send("/chat/completions", body, timeout, key)
        used, problem = said.get("usage") or {}, said.get("error") or ((said.get("choices") or [{}])[0].get("error"))
        if used.get("cost") is not None: cost = float(used["cost"])
        elif status in (400, 401, 402, 403, 404, 429, 503): cost = 0.0  # Refused before any work was done.
        about |= {"end": status, "provider": said.get("provider"), "in": used.get("prompt_tokens"), "out": used.get("completion_tokens")}
    except (OSError, http.client.HTTPException) as error: raise RuntimeError(f"{model}: {type(error).__name__}") from None
    finally: PURSE.pay(held, cost, about)
    if status == 402:  # The account's credit, not our limit; calls under way at the same time count against it.
        PURSE.empty = True
        raise OverLimit(f"OpenRouter: {str((problem or {}).get('message'))[:200]}")
    if problem or status != 200: raise (Refused if status in (400, 401, 403, 404) else RuntimeError)(f"{model}: {status} {str((problem or {}).get('message'))[:200]}")
    choice = said["choices"][0]
    if not choice["message"].get("content"): raise (Refused if choice.get("finish_reason") == "length" else RuntimeError)(f"{model}: an empty answer ({choice.get('finish_reason')})")
    return choice["message"]["content"]
