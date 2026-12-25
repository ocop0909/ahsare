"""Optional Python 3.11+ adapter embedded in the CLI. No user source is executed."""

import argparse
import hashlib
import json
import os
import re
import shlex
import sqlite3
import subprocess
import sys
from pathlib import Path

BINARY, STATE, *ARGS = sys.argv[1:]
request_api = globals()["request_api"]
# The CLI injects the sibling module before executing this adapter.
REQUEST_MODES = request_api["REQUEST_MODES"]
request_mode = request_api["request_mode"]
MODES = (
    *REQUEST_MODES,
    "dna",
    "context",
    "note",
    "failed",
    "history",
    "handoff",
    "resume",
    "forget",
    "cost",
    "meter",
    "preview",
    "repair",
    "ask",
    "grammar",
    "select",
    "merge",
    "define",
    "expand",
    "encode",
    "estimate",
    "choose",
    "outcome",
    "budget",
    "sync",
    "judge",
)
parser = argparse.ArgumentParser(prog="ahsare agent", allow_abbrev=False)
parser.add_argument("mode", choices=MODES)
parser.add_argument("items", nargs="*")
parser.add_argument("--tokens", type=int)
parser.add_argument("--encoding", choices=["cl100k_base", "o200k_base", "bytes"])
parser.add_argument("--known")
parser.add_argument("--task")
parser.add_argument("--learn", action="store_true")
parser.add_argument("--strict", action="store_true")
parser.add_argument("--gbnf", action="store_true")
parser.add_argument("--keys", action="store_true")
parser.add_argument("--regions", action="store_true")
split = ARGS.index("--") if "--" in ARGS else len(ARGS)
opt = parser.parse_intermixed_args(ARGS[:split])
forward = ARGS[split + 1 :]
mode, items = opt.mode, opt.items
os.umask(0o077)


class Refused(Exception):
    pass


def require(ok, msg="E_ARGS"):
    if not ok:
        raise Refused(msg)


def dump(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def key(text):
    return hashlib.sha256(text.encode()).hexdigest()[:16]


def load_encoder():
    if opt.encoding == "bytes":
        require(opt.tokens is None, "E_TOKENIZER")
        return None
    try:
        import tiktoken
    except ImportError:
        if (
            opt.encoding
            or opt.tokens is not None
            or opt.task
            or mode in ("estimate", "choose", "outcome", "budget", "judge")
        ):

            class Embedded:
                name = opt.encoding or "cl100k_base"

                def encode_ordinary(self, text):
                    return range(int(tool("tokens", self.name, stdin=text)))

            return Embedded()
        return None
    try:
        return tiktoken.get_encoding(opt.encoding or "cl100k_base")
    except Exception as exc:
        raise Refused("E_TOKENIZER vocabulary unavailable") from exc


def size(text):
    if encoder:
        return len(encoder.encode_ordinary(text))
    return len(text.encode())


def tool(*args, stdin=""):
    p = subprocess.run(
        [BINARY, *args], input=stdin, encoding="utf-8", capture_output=True, timeout=60, check=False
    )
    if p.returncode:
        raise Refused(p.stderr.strip()[:1024] or "E_TOOL")
    return p.stdout.rstrip("\n")


def storage():
    path = Path(STATE)
    path.parent.mkdir(parents=True, exist_ok=True)
    require(not path.is_symlink(), "E_MEMORY path")
    db = sqlite3.connect(path, timeout=5)
    db.executescript("""
      CREATE TABLE IF NOT EXISTS terms(id TEXT PRIMARY KEY, unit TEXT, labels TEXT);
      CREATE TABLE IF NOT EXISTS proposals(ref TEXT PRIMARY KEY, stamp TEXT, view TEXT,
          history TEXT DEFAULT '[]', pending TEXT);
      CREATE TABLE IF NOT EXISTS economy(model TEXT, unit TEXT, style TEXT, calls INTEGER,
          passed INTEGER, total INTEGER, PRIMARY KEY(model,unit,style));
      CREATE TABLE IF NOT EXISTS views(label TEXT PRIMARY KEY, ref TEXT, records TEXT);
      CREATE TABLE IF NOT EXISTS budgets(task TEXT PRIMARY KEY, unit TEXT, cap INTEGER, spent INTEGER);
      CREATE TABLE IF NOT EXISTS trials(ref TEXT PRIMARY KEY,payload TEXT);
      CREATE TABLE IF NOT EXISTS dictionary(alias TEXT PRIMARY KEY, body TEXT UNIQUE);
      CREATE TABLE IF NOT EXISTS results(model TEXT, encoding TEXT, method TEXT,
        calls INTEGER, passes INTEGER, tokens INTEGER, PRIMARY KEY(model,encoding,method));
      CREATE TABLE IF NOT EXISTS notes(
        seq INTEGER PRIMARY KEY AUTOINCREMENT, target TEXT, kind TEXT, content TEXT,
        revision TEXT, UNIQUE(target,kind,content,revision));
      CREATE TABLE IF NOT EXISTS saves(
        label TEXT PRIMARY KEY, summary TEXT, snapshot TEXT, seq INTEGER);
      CREATE TABLE IF NOT EXISTS menus(
        ref TEXT UNIQUE, payload TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS traffic(
        mode TEXT, unit TEXT, failed INTEGER, calls INTEGER, sent INTEGER, received INTEGER,
        PRIMARY KEY(mode,unit,failed));
    """)
    return db


def remember_cost(ok, reply):
    unit = encoder.name if encoder else "bytes"
    request = shlex.join(["ahsare", "agent", *ARGS])
    db.execute(
        """INSERT INTO traffic VALUES (?,?,?,1,?,?)
                  ON CONFLICT(mode,unit,failed) DO UPDATE SET calls=calls+1,
                  sent=sent+excluded.sent,received=received+excluded.received""",
        (
            mode if mode != "meter" or not forward or not ok else "meter/" + forward[0],
            unit,
            int(not ok),
            size(request),
            size(reply + "\n"),
        ),
    )
    db.commit()


def budget():
    require(not opt.task and encoder and len(items) in (1, 2))
    label = items[0]
    require(re.fullmatch(r"[a-zA-Z0-9_-]{1,48}", label))
    if len(items) == 2:
        require(items[1].isdecimal() and 0 < int(items[1]) <= 1000000000)
        new = db.execute(
            "INSERT OR IGNORE INTO budgets VALUES (?,?,?,0)", (label, encoder.name, int(items[1]))
        )
        require(new.rowcount, "E_EXISTS")
    row = db.execute("SELECT unit,cap,spent FROM budgets WHERE task=?", (label,)).fetchone()
    require(row, "E_TASK")
    return dump(
        {
            "task": label,
            "unit": row[0],
            "cap": row[1],
            "spent": row[2],
            "remaining": row[1] - row[2],
        }
    )


def charge(text, ok):
    if not opt.task:
        return
    require(encoder and mode not in ("budget", "cost"), "E_TASK")
    count = size(shlex.join(["ahsare", "agent", *ARGS])) + size(text + "\n")
    row = db.execute("SELECT unit,cap-spent FROM budgets WHERE task=?", (opt.task,)).fetchone()
    require(row and row[0] == encoder.name, "E_TASK")
    if ok:
        require(count <= row[1], f"E_TASK_BUDGET need={count} left={row[1]}")
    db.execute("UPDATE budgets SET spent=MIN(cap,spent+?) WHERE task=?", (count, opt.task))


def sync():
    require(len(items) >= 2 and re.fullmatch(r"[\w-]{1,48}", items[0]))
    label = items.pop(0)
    # Rebuild from current mandatory and ranked records. A changed focus
    # expires unrelated entries, including records that were deleted.
    full = context().split("\n")
    ref = full[0].split()[0][4:]
    records = full[1:]
    require(len(records) <= 2048 and sum(map(len, records)) <= 1 << 20, "E_LIMIT sync")
    old = db.execute("SELECT ref,records FROM views WHERE label=?", (label,)).fetchone()
    if opt.known:
        require(old and old[0] == opt.known, "E_STALE")
        before = json.loads(old[1])
    else:
        before = []
    # Stable content keys, plus ordered insertion offsets. No implicit
    # reuse unless the caller confirms the exact previous reference.
    index = {v: i for i, v in enumerate(before)}
    require(len(index) == len(before) and len(set(records)) == len(records), "E_VIEW")
    retained = [index[v] for v in records if v in index]
    if opt.known and retained != sorted(retained):
        before = []
        index = {}
    present = set(records)
    delta = {"ref": ref, "omitted": int(full[0].split()[1].split("=")[1])}
    if not before:
        delta["reset"] = records
    else:
        delta["remove"] = [i for i, v in enumerate(before) if v not in present]
        delta["insert"] = [[i, v] for i, v in enumerate(records) if v not in index]
    db.execute("INSERT OR REPLACE INTO views VALUES(?,?,?)", (label, ref, dump(records)))
    db.execute(
        "DELETE FROM views WHERE rowid NOT IN (SELECT rowid FROM views ORDER BY rowid DESC LIMIT 16)"
    )
    return dump(delta)


def judge():
    require(encoder and len(items) == 3)
    ref, answer, expected = items
    row = db.execute("SELECT payload FROM trials WHERE ref=?", (ref,)).fetchone()
    require(row, "E_TRIAL")
    trial = json.loads(row[0])
    require(trial["at"] == dna["revision"], "E_STALE")
    require(trial["unit"] == encoder.name, "E_TOKENIZER")
    require(expected in trial["options"].values(), "E_EXPECTED")
    opt.strict = trial["strict"]
    candidate(trial["target"], expected)
    passed = trial["options"].get(answer) == expected
    used = trial["sent"] + size(answer)
    record(trial["model"], trial["method"], passed, used)
    db.execute("DELETE FROM trials WHERE ref=?", (ref,))
    return dump({"pass": passed, "tokens": used, "method": trial["method"]})


def accounting():
    require(not items)
    rows = db.execute("""SELECT mode,unit, SUM(calls),SUM(calls*failed),SUM(sent),SUM(received)
                         FROM traffic GROUP BY unit,mode ORDER BY unit,mode""")
    return dump(
        [
            dict(zip(("operation", "unit", "calls", "failed", "request", "reply"), row))
            for row in rows
        ]
    )


def address(name):
    require(name.startswith("@id:") and name[4:] in dna["ids"], "E_ID")
    return tuple(dna["ids"][name[4:]])


def history(target, since=0):
    return [
        {"seq": i, "kind": k, "text": t, "at": r}
        for i, k, t, r in db.execute(
            "SELECT seq,kind,content,revision FROM notes WHERE target=? AND seq>? ORDER BY seq DESC",
            (target, since),
        )
    ]


def snapshot():
    data = {"module:" + p: m["hash"] for p, m in dna["modules"].items()}
    data.update({"id:" + i: dump(loc) for i, loc in dna["ids"].items()})
    data["rules"] = key(dump(dna["rules"]))
    return data


def session():
    require(items and re.fullmatch(r"[a-zA-Z0-9_-]{1,48}", items[0]))
    label = items[0]
    if mode == "handoff":
        require(len(items) == 2 and 0 < len(items[1]) <= 2048)
        db.execute(
            """INSERT OR REPLACE INTO saves VALUES(?,?,?,
                      (SELECT COALESCE(max(seq),0) FROM notes))""",
            (label, items[1], dump(snapshot())),
        )
        return "saved " + label + " " + dna["revision"]
    require(len(items) == 1)
    row = db.execute("SELECT summary,snapshot,seq FROM saves WHERE label=?", (label,)).fetchone()
    require(row, "E_HANDOFF")
    summary, old, seq = row
    old, now = json.loads(old), snapshot()
    delta = {
        k: ("removed" if k not in now else "added" if k not in old else "changed")
        for k in old.keys() | now.keys()
        if old.get(k) != now.get(k)
    }
    changed = {k[7:] for k in delta if k.startswith("module:")}
    affected = {loc for loc in nodes if loc[0] in changed}
    pending = list(affected)
    while pending:
        for caller in incoming.get(pending.pop(), []):
            if caller not in affected:
                affected.add(caller)
                pending.append(caller)
    notes = [
        {"target": t, "kind": k, "text": c}
        for t, k, c in db.execute(
            "SELECT target,kind,content FROM notes WHERE seq>? ORDER BY seq", (seq,)
        )
    ]
    return dump(
        {
            "next": summary,
            "delta": delta,
            "notes": notes,
            "review": sorted(names.get(loc, list(loc)) for loc in affected if loc in names),
            "unchecked": [p for p, m in dna["modules"].items() if "unchecked" in m],
        }
    )


def context():
    require(items)
    words = set(re.findall(r"\w+", " ".join(items).casefold()))
    if items[0].startswith("@id:"):
        first = address(items[0])
    else:

        def score(loc):
            name = loc[1].casefold()
            return sum(
                5 if w == name else 3 if w in name else 1 if w in loc[0].casefold() else 0
                for w in words
            )

        require(nodes, "E_NAME")
        ranked = sorted(nodes, key=lambda x: (-score(x), x))
        require(score(ranked[0]), "E_NAME")
        tied = [loc for loc in ranked if score(loc) == score(ranked[0])]
        require(len(tied) == 1, "E_AMBIGUOUS " + dump([names.get(x, x) for x in tied[:8]]))
        first = ranked[0]
    target = names.get(first)

    def line(loc):
        return dump({"id": names.get(loc), "path": loc[0], "interface": nodes[loc]["signature"]})

    mandatory = [line(first)]
    protected = {first}
    frontier = [first]
    while frontier:
        for parent in incoming.get(frontier.pop(), []):
            if parent not in protected:
                protected.add(parent)
                frontier.append(parent)
    for rule in dna["rules"]:
        owner = dna["ids"].get(rule["id"])
        if owner is None or tuple(owner) in protected:
            mandatory.append(dump({"never": rule}))
    notes = history(target) if target else []
    if mode == "sync":
        notes = [n for n in notes if n["kind"] != "failed" or n["at"] == dna["revision"]]
        paths = {
            first[0],
            *(loc[0] for loc in nodes[first]["calls"]),
            *(loc[0] for loc in incoming.get(first, [])),
        }
        mandatory.extend(
            dump({"module": path, "stamp": dna["modules"][path]["hash"][:16]})
            for path in sorted(paths)
            if path in dna["modules"]
        )
        if target:
            info = json.loads(tool("intent", "manual", target))["functions"][0]
            mandatory.append(
                dump({"rule": info["rule"], "affine": info["affine"], "isolated": info["isolated"]})
            )
    optional = [dump(n) for n in notes]

    # Keep direct dependencies before callers. Nearby keyword hits break ties.
    def priority(loc):
        return (-sum(w in loc[1].casefold() for w in words), loc)

    for relation, linked in (
        ("calls", [tuple(x) for x in nodes[first]["calls"]]),
        ("caller", incoming.get(first, [])),
    ):
        for loc in sorted(set(linked), key=priority):
            if loc in nodes:
                optional.append(relation + " " + line(loc))
            else:
                mandatory.append("unchecked " + dump(loc))
    # Bind the reference to the complete records, project revision and budget.
    ref = key(
        dump(
            [dna["revision"], mandatory, optional, opt.tokens, encoder.name if encoder else "bytes"]
        )
    )
    if mode == "context" and opt.known == ref:
        return "same " + ref

    def render(count):
        head = f"ref={ref} omitted={len(optional) - count}"
        return "\n".join([head, *mandatory, *optional[:count]])

    if opt.tokens is None or mode == "sync":
        return render(len(optional))
    # Check the final joined text, since BPE lengths need not be additive.
    best = None
    for i in range(len(optional) + 1):
        text = render(i)
        if size(text + "\n") <= opt.tokens:
            best = text
        elif i or len(optional) > 1:
            break
    require(best is not None, f"E_BUDGET need={size(render(0) + chr(10))}")
    return best


def preview(text):
    flags = ["--strict"] if opt.strict else []
    return json.loads(tool("change", "-", "--json", "--bytes", "65536", *flags, stdin=text))


def short_failure(exc):
    try:
        message = json.loads(str(exc))["message"]
    except (ValueError, KeyError, TypeError):
        message = str(exc)
    return message.replace("expected=", "want=")[:320]


def candidate(target, spec):
    require(not re.search(r"\s", spec))
    if mode == "preview":
        require(
            not any(
                n["kind"] == "failed" and n["text"] == spec and n["at"] == dna["revision"]
                for n in history(target)
            ),
            "E_REPEATED " + target,
        )
    request = f"change {target} {spec}"
    result = preview(request)
    return {"request": request, "revision": result["revision"], "proved": result["proofs"]}


def repairs(target, spec, error):
    # A boundary witness can suggest trimming an endpoint. Re-prove every
    # surviving option against the whole project. Never silently change intent.
    options = set()
    for match in re.finditer(r"(?:^|,)(\w+)=(-?\d+)\.\.(-?\d+)(?=,|=>)", spec):
        _name, first, last = match.groups()
        lo, hi = int(first), int(last)
        if lo >= hi:
            continue
        for a, b in [(lo + 1, hi), (lo, hi - 1)]:
            alt = spec[: match.start(2)] + f"{a}..{b}" + spec[match.end(3) :]
            options.add(alt)
        if len(options) >= 8:
            break
    valid = []
    for option in sorted(options):
        try:
            valid.append(candidate(target, option))
        except Refused:
            pass
    require(valid, error)
    return dump({"rejected": error, "review": valid})


def dictionary():
    require(len(items) == (2 if mode == "define" else 1))
    value = items[0]
    if mode == "encode":
        require(0 < len(value) <= 1024 and not value.startswith("~"))
        row = db.execute("SELECT alias FROM dictionary WHERE body=?", (value,)).fetchone()
        return "~" + row[0] if row and size("~" + row[0]) < size(value) else value
    if mode == "expand":
        return expand(value)
    require(re.fullmatch(r"[a-z][a-z0-9_]{0,15}", value))
    spec = items[1]
    require(0 < len(spec) <= 1024 and not spec.startswith("~") and not re.search(r"\s", spec))
    count = db.execute("SELECT COUNT(*) FROM dictionary").fetchone()[0]
    require(count < 256, "E_LIMIT dictionary")
    saved = db.execute("INSERT OR IGNORE INTO dictionary VALUES(?,?)", (value, spec))
    require(saved.rowcount, "E_DUPLICATE")
    return "~" + value


def expand(spec):
    if not spec.startswith("~"):
        return spec
    row = db.execute("SELECT body FROM dictionary WHERE alias=?", (spec[1:],)).fetchone()
    require(row, "E_ALIAS")
    return row[0]


METHODS = ("plain", "regions", "keys")


def record(model, method, passed, tokens):
    db.execute(
        """INSERT INTO results VALUES(?,?,?,1,?,?)
               ON CONFLICT(model,encoding,method) DO UPDATE SET
               calls=calls+1, passes=passes+excluded.passes, tokens=tokens+excluded.tokens""",
        (model, encoder.name, method, int(passed), tokens),
    )


def optimize():
    require(encoder, "E_TOKENIZER")
    require(items and re.fullmatch(r"[\w./:-]{1,96}", items[0]))
    model = items[0]
    if mode == "outcome":
        require(len(items) == 5)
        _, method, result, a, b = items
        require(
            method in METHODS
            and result in ("pass", "fail")
            and all(v.isdecimal() and len(v) <= 8 for v in (a, b))
        )
        tokens = int(a) + int(b)
        require(tokens > 0)
        record(model, method, result == "pass", tokens)
        return "recorded"
    require(3 <= len(items) <= 34)
    target = items[1]
    address(target)
    options = validated(target, items[2:])
    regions = [s.split(" ", 2)[2] for s in options]
    letters = dict(zip("ABCDEFGHIJKLMNOPQRSTUVWXYZ012345", regions))
    requests = {
        "plain": ("Copy one line.\n" + "\n".join(options), options),
        "regions": (f"Target {target}. Copy one line.\n" + "\n".join(regions), regions),
        "keys": (
            f"Target {target}. Reply with one key.\n"
            + "\n".join(k + " " + v for k, v in letters.items()),
            list(letters),
        ),
    }
    estimates = {}
    for method, (prompt, answers) in requests.items():
        sent = size(prompt)
        reply = max(map(size, answers))
        calls, passes, tokens = db.execute(
            "SELECT calls,passes,tokens FROM results WHERE model=? AND encoding=? AND method=?",
            (model, encoder.name, method),
        ).fetchone() or (0, 0, 0)
        # One simulated success at today's upper bound as a cold-start prior.
        score = (tokens + sent + reply) / (passes + 1)
        estimates[method] = {
            "input": sent,
            "max_reply": reply,
            "calls": calls,
            "passed": passes,
            "per_pass": round(score, 3),
        }
    best = min(METHODS, key=lambda m: estimates[m]["per_pass"])
    if mode == "estimate":
        return dump({"model": model, "unit": encoder.name, "methods": estimates, "best": best})
    prompt, answers = requests[best]
    view = {"method": best, "prompt": prompt}
    if best == "keys":
        view["ref"] = store_menu(target, letters)
    if opt.learn:
        ref = os.urandom(8).hex()
        payload = {
            "unit": encoder.name,
            "at": dna["revision"],
            "model": model,
            "method": best,
            "options": dict(zip(answers, regions, strict=True)),
            "sent": size(prompt),
            "target": target,
            "strict": opt.strict,
        }
        db.execute("INSERT INTO trials VALUES(?,?)", (ref, dump(payload)))
        db.execute(
            "DELETE FROM trials WHERE rowid NOT IN (SELECT rowid FROM trials ORDER BY rowid DESC LIMIT 128)"
        )
        view["trial"] = ref
    return dump(view)


def store_menu(target, options):
    payload = dump(
        {"options": options, "target": target, "strict": opt.strict, "at": dna["revision"]}
    )
    ref = key(payload)
    db.execute("INSERT OR REPLACE INTO menus VALUES(?,?)", (ref, payload))
    db.execute(
        "DELETE FROM menus WHERE rowid NOT IN (SELECT rowid FROM menus ORDER BY rowid DESC LIMIT 32)"
    )
    return ref


def validated(target, specs):
    require(1 <= len(specs) <= 32 and all(len(s) <= 1024 for s in specs))
    accepted = []
    for spec in dict.fromkeys(map(expand, specs)):
        try:
            accepted.append(candidate(target, spec)["request"])
        except Refused as exc:
            if len(specs) == 1:
                raise Refused(short_failure(exc)) from exc
    require(accepted, "E_NO_CANDIDATE")
    return accepted


def plans():
    require(len(items) >= 2)
    target, *specs = items
    address(target)
    require(all(len(s) <= 1024 for s in specs))
    if mode in ("preview", "repair"):
        require(len(specs) == 1)
        specs[0] = expand(specs[0])
        try:
            return dump(candidate(target, specs[0]))
        except Refused as exc:
            err = short_failure(exc)
            if mode == "preview":
                fields = err.split()
                if len(fields) >= 5 and fields[0] == "E_PRESERVE" and fields[-1].startswith("@id:"):
                    err = " ".join((fields[0], fields[-1], fields[1]))
                if len(fields) == 3 and fields[0] == "E_REGION" and fields[1].startswith("want="):
                    err = " ".join((fields[0], fields[-1], fields[1]))
                raise Refused(err) from exc
            return repairs(target, specs[0], err)
    accepted = validated(target, specs)
    if opt.keys:
        require(not opt.gbnf)
        letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ012345"
        options = {letters[i]: cmd.split(" ", 2)[2] for i, cmd in enumerate(accepted)}
        ref = store_menu(target, options)
        return dump(
            {
                "options": options,
                "target": target,
                "ref": ref,
                "grammar": "root ::= " + " | ".join(dump(k) for k in options),
            }
        )
    if opt.regions:
        accepted = [cmd.split(" ", 2)[2] for cmd in accepted]
    if opt.gbnf:
        return "root ::= " + " | ".join(json.dumps(s, ensure_ascii=False) for s in accepted)
    return dump({"type": "string", "enum": accepted})


def merge():
    require(2 <= len(items) <= 8)
    groups = {}
    extras = []
    for path in items:
        with open(path, "rb") as f:
            data = f.read(16385)
        require(len(data) <= 16384, "E_LIMIT")
        text = data.decode()
        try:
            preview(text)
        except Refused as exc:
            raise Refused("E_PART " + short_failure(exc)) from exc
        for row in text.splitlines():
            if not row.strip() or row.lstrip().startswith("#"):
                continue
            action, target, spec = row.split()
            if action == "change":
                groups.setdefault(target, []).append(spec)
            elif row not in extras:
                extras.append(row)
    combined = "\n".join([f"change {t} {'|'.join(parts)}" for t, parts in groups.items()] + extras)
    try:
        result = preview(combined)
    except Refused as exc:
        raise Refused("E_CONFLICT " + short_failure(exc)) from exc
    return dump({"request": combined, "revision": result["revision"], "proved": result["proofs"]})


def ask():
    """Find a concrete disagreement between two verified changes."""
    import itertools

    require(len(items) == 3)
    target, left, right = items
    loc = address(target)
    signature = nodes[loc]["signature"].split("(", 1)[1].split(")", 1)[0]
    params = [field.split(":", 1) for field in signature.split(",") if field]
    require(all(len(p) == 2 and p[1] in ("Bool", "Int") for p in params), "E_SIGNATURE")
    cuts = {name: {False, True} if ty == "Bool" else {-(2**63), 0} for name, ty in params}

    def parse(spec):
        candidate(target, spec)
        regions = []
        for term in spec.split("|"):
            fields, result = term.split("=>")
            limits = {}
            for pair in fields.split(","):
                name, value = pair.split("=")
                if value in ("true", "false"):
                    lo = hi = value == "true"
                elif ".." in value:
                    a, b = value.split("..")
                    lo, hi = int(a or -(2**63)), int(b or 2**63 - 1)
                else:
                    lo = hi = int(value)
                if type(lo) is int:
                    cuts[name].add(lo)
                    if hi < 2**63 - 1:
                        cuts[name].add(hi + 1)
                limits[name] = (lo, hi)
            regions.append(
                (
                    limits,
                    json.loads(result)
                    if result.startswith('"')
                    else (json.loads(result) if result in ("true", "false") else int(result)),
                )
            )
        return regions

    def outcome(regions, point):
        for limits, result in regions:
            if all(lo <= point[k] <= hi for k, (lo, hi) in limits.items()):
                return ("set", result)
        return ("keep", None)

    a, b = parse(left), parse(right)
    for i, values in enumerate(
        itertools.product(*(sorted(v, key=lambda x: (abs(x), x)) for v in cuts.values()))
    ):
        require(i < 4096, "E_LIMIT")
        point = dict(zip(cuts, values))
        x, y = outcome(a, point), outcome(b, point)
        if x != y:
            return dump({"ask": point, "left": x, "right": y})
    return "same"


def execute():
    global dna, nodes, names, incoming
    require(not forward or mode == "meter")
    require(not opt.keys or mode == "grammar")
    require(not opt.regions or (mode == "grammar" and not opt.keys))
    require(opt.tokens is None or 1 <= opt.tokens <= 65536, "E_BUDGET")
    if mode == "meter":
        require(not opt.strict and not opt.gbnf and opt.known is None)
        require(
            not items
            and forward
            and forward[0]
            in ("context", "look", "never", "choices", "compare", "delta", "fill", "change")
        )
        require(
            not any(
                word in forward
                for word in ("--apply", "--remember", "--save", "--forget", "--show", "-")
            ),
            "E_READ_ONLY",
        )
        return tool(*forward)
    require(not opt.gbnf or mode == "grammar")
    require(opt.known is None or mode in ("context", "sync"))
    require(not opt.learn or mode == "choose")
    if mode == "budget":
        return budget()
    require(
        not opt.strict
        or mode in ("preview", "repair", "grammar", "ask", "merge", "estimate", "choose")
    )
    if mode in ("define", "expand", "encode"):
        return dictionary()
    if mode == "outcome":
        return optimize()
    if mode == "cost":
        return accounting()
    if mode == "forget":
        require(len(items) == 1 and items[0].isdecimal())
        count = db.execute("DELETE FROM notes WHERE seq=?", (int(items[0]),)).rowcount
        require(count, "E_NOTE")
        return "forgot " + items[0]
    dna = json.loads(tool("memory", "dna"))
    if mode in REQUEST_MODES:
        answer = request_mode(
            mode,
            items,
            db,
            tool,
            dna,
            require,
            dump,
            key,
            size,
            encoder.name if encoder else "bytes",
        )
        if mode == "understand" and opt.tokens is not None:
            # Drop evidence in groups, never truncate a record or leave out scope.
            view = json.loads(answer)
            for group in (
                ("top",),
                ("checks", "witness"),
                ("name", "op", "amount", "from_unit", "hint", "new"),
            ):
                if size(answer + "\n") <= opt.tokens:
                    break
                for field in group:
                    view.pop(field, None)
                answer = dump(view)
        return answer
    nodes = {(n["path"], n["name"]): n for n in dna["nodes"]}
    names = {tuple(loc): "@id:" + i for i, loc in dna["ids"].items()}
    incoming = {}
    for loc, node in nodes.items():
        for dest in node["calls"]:
            incoming.setdefault(tuple(dest), []).append(loc)
    if mode == "sync":
        return sync()
    if mode == "judge":
        return judge()
    if mode in ("choose", "estimate"):
        return optimize()
    if mode == "dna":
        require(not items)
        return dump(dna)
    if mode == "context":
        return context()
    if mode in ("handoff", "resume"):
        return session()
    if mode in ("note", "failed", "history"):
        require(len(items) == (1 if mode == "history" else 2))
        target = items[0]
        address(target)
        if mode == "history":
            return dump(history(target))
        require(0 < len(items[1]) <= 2048)
        row = db.execute(
            "INSERT OR IGNORE INTO notes(target,kind,content,revision) VALUES(?,?,?,?)",
            (target, mode, items[1], dna["revision"]),
        )
        require(row.rowcount, "E_DUPLICATE")
        return "recorded " + str(row.lastrowid)
    if mode == "select":
        require(len(items) == 2)
        ref, choice = items
        row = db.execute("SELECT payload FROM menus WHERE ref=?", (ref,)).fetchone()
        require(row and key(row[0]) == ref, "E_MENU")
        menu = json.loads(row[0])
        require(menu["at"] == dna["revision"], "E_STALE")
        require(choice in menu["options"], "E_CHOICE")
        opt.strict = menu["strict"]
        address(menu["target"])
        return dump(candidate(menu["target"], menu["options"][choice]))
    if mode == "merge":
        return merge()
    if mode == "ask":
        return ask()
    return plans()


try:
    encoder = load_encoder()
    db = storage()
    try:
        if opt.task or mode in ("sync", "judge") or mode in REQUEST_MODES:
            db.execute("BEGIN IMMEDIATE")
        if opt.task:
            require(encoder and mode not in ("budget", "cost"), "E_TASK")
            task = db.execute(
                "SELECT unit,cap-spent FROM budgets WHERE task=?", (opt.task,)
            ).fetchone()
            require(task and task[0] == encoder.name, "E_TASK")
            require(task[1] > size(shlex.join(["ahsare", "agent", *ARGS])), "E_TASK_BUDGET")
        answer = execute()
        charge(answer, True)
        if opt.tokens is not None:
            need = size(answer + "\n")
            require(need <= opt.tokens, f"E_BUDGET need={need}")
        if mode != "cost":
            remember_cost(True, answer)
        print(answer)
    except (Refused, OSError, ValueError, OverflowError, subprocess.TimeoutExpired) as exc:
        db.rollback()
        reason = short_failure(exc) if isinstance(exc, Refused) else "E_INPUT " + type(exc).__name__
        if opt.task and not reason.startswith("E_TASK"):
            db.execute("BEGIN IMMEDIATE")
            charge(reason, False)
        remember_cost(False, reason)
        sys.exit(reason)
except (Refused, sqlite3.Error, OSError) as exc:
    sys.exit(str(exc) if isinstance(exc, Refused) else "E_MEMORY " + type(exc).__name__)
