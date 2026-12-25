"""Small bilingual request grammar. Only the native verifier can authorize a goal."""

import json
import re
import unicodedata
from fractions import Fraction

# Unit -> (dimension, factor in base units, accepted spellings).
UNITS = {
    "count": ("count", 1, "count items adet"),
    "ms": ("time", 1, "ms milliseconds milisaniye"),
    "s": ("time", 1000, "s second seconds saniye"),
    "min": ("time", 60000, "min minute minutes dakika"),
    "h": ("time", 3600000, "h hour hours saat"),
    "B": ("data", 1, "b byte bytes bayt"),
    "KiB": ("data", 1024, "kib"),
    "MiB": ("data", 1048576, "mib"),
    "TRY": ("money", 100, "tl try lira"),
    "kurus": ("money", 1, "kuruş kurus"),
}
SPELLINGS = {word: u for u, (_, _, forms) in UNITS.items() for word in forms.split()}
RULE = re.compile(r"(?:(\w+)([&|]))?(\w+)(<=|>=|<|>)([0-9]+)")
REQUEST_MODES = (
    "term",
    "terms",
    "unterm",
    "rank",
    "understand",
    "relay",
    "brief",
    "retry",
    "economy",
)


def normalize(text):
    text = unicodedata.normalize("NFC", text).replace("İ", "i").lower()
    return " ".join(text.split())


def normalize_query(text):
    query = normalize(text).removesuffix(".").replace("’", "'")
    return query.removesuffix(". diğer hiçbir şeyi değiştirme").removesuffix(
        ". preserve everything else"
    )


def tokens(text):
    return set(re.findall(r"[^\W_]+", normalize(text)))


NUMBER = r"(%?[0-9]{1,19}(?:[.,][0-9]{1,6})?%?)(?: ([a-zçğıöşü]+))?"


def from_to(text):
    """Match an explicit old value and direction. Both units must be known."""
    patterns = [
        r"(set|lower|reduce|increase|raise) @ from # to #",
        r"@(?: sınırını)? #'(?:den|dan|ten|tan) #'(?:ye|ya|e|a) (indir|düşür|yükselt|çıkar|getir)",
    ]
    for i, pattern in enumerate(patterns):
        m = re.fullmatch(pattern.replace("#", NUMBER), text)
        if m:
            if i:
                old, source, new, unit, verb = m.groups()
            else:
                verb, old, source, new, unit = m.groups()
            return ("set", new, unit, old, source, verb)
    return None


def parse_action(text):
    # The complete target has already been replaced with @. Full matches
    # prevent dropped conditions, extra values, negation and trailing commands.
    patterns = {
        "set": [r"set @ to #", r"@(?: sınırını)? # yap"],
        "add": [r"increase @ by #", r"@(?: sınırını)? # (?:artır|arttır)"],
        "sub": [r"(?:reduce|decrease) @ by #", r"@(?: sınırını)? # (?:azalt|düşür)"],
        "max": [r"reject # or more for @", r"@ için # ve üzerini reddet"],
        "<=": [r"allow @ up to #", r"@ için en fazla #"],
        "<": [r"allow @ below #", r"@ için # altı"],
        ">=": [r"allow @ at least #", r"@ için en az #"],
        ">": [r"allow @ above #", r"@ için # üzeri"],
    }
    for op, options in patterns.items():
        for pattern in options:
            match = re.fullmatch(
                pattern.replace("#", NUMBER),
                text,
            )
            if match:
                return op, *match.groups()
    return from_to(text)


def calculate(old, operator, unit, action):
    if len(action) > 3:
        previous = calculate(old, operator, unit, ("set", action[3], action[4]))
        if isinstance(previous, str):
            return previous
        if previous != old:
            return "stale"
        new = calculate(old, operator, unit, action[:3])
        if isinstance(new, str):
            return new
        verb = action[5]
        if (verb in ("lower", "reduce", "indir", "düşür") and new >= old) or (
            verb in ("increase", "raise", "yükselt", "çıkar") and new <= old
        ):
            return "verb"
        return new
    op, number, spelling = action
    amount = Fraction(number.strip("%").replace(",", "."))
    if "%" in number:
        if spelling or op not in ("add", "sub") or number.count("%") != 1:
            return "percentage"
        delta = amount * old / 100
    else:
        source = SPELLINGS.get(spelling) if spelling else unit
        if source not in UNITS or UNITS[source][0] != UNITS[unit][0]:
            return "unit"
        delta = amount * UNITS[source][1] / UNITS[unit][1]
    if delta.denominator != 1:
        return "rounding"
    new = int(delta)
    if op in ("add", "sub"):
        new = old + (new if op == "add" else -new)
    elif op != "set":
        desired = "<" if op == "max" else op
        if operator[0] != desired[0]:
            return "direction"
        # Normalize to the last accepted integer (upper bounds), or the first
        # accepted integer (lower bounds), then back to the existing operator.
        new += (int(operator in ("<", ">")) - int(desired in ("<", ">"))) * (
            1 if operator[0] == "<" else -1
        )
    if not 0 <= new < 2**63:
        return "range"
    return new


def ranks(query, functions, terms, dna):
    words = tokens(query)
    callers = {}
    for node in dna["nodes"]:
        for dest in node["calls"]:
            callers.setdefault(tuple(dest), set()).update(tokens(node["name"]))
    result = []
    for f in functions:
        ident = "@id:" + f["target"]
        unit, labels = terms.get(ident, ("count", []))
        names = [normalize(v) for v in [*labels, f["name"], ident]]
        exact = [
            name for name in names if re.search(r"(?<![\w:])" + re.escape(name) + r"(?!\w)", query)
        ]
        hits = words & tokens(" ".join(names))
        callers_hit = words & callers.get((f["path"], f["name"]), set())
        signature = words & tokens(f["signature"])
        if not (hits or exact or callers_hit or signature):
            continue
        score = 10 * len(hits) + 3 * len(callers_hit) + len(signature)
        if exact:
            score += 1000 + max(map(len, exact))
        if any(SPELLINGS.get(w) == unit for w in words):
            score += 2
        reason = sorted(exact or hits or callers_hit or signature)
        result.append(
            (
                {"id": ident, "score": score, "why": reason, "rule": f["rule"], "unit": unit},
                f,
                names,
            )
        )
    return sorted(result, key=lambda r: (-r[0]["score"], r[0]["id"]))


def evaluate(query, ranked, tool, require):
    top = [x[0]["id"] for x in ranked[:3]]

    def ask(reason, question, previous=None):
        if re.search(r"[çğıöşü]|\b(yap|artır|azalt|indir|veya|reddet|sadece)\b", query):
            question = {
                "scope": "Kural hangi koşulda değişsin?",
                "request": "Hangi değere ya da ne kadar değişsin?",
                "unit": "Hangi uyumlu birimi kullanayım?",
                "rounding": "Yuvarlama sonrasında hangi tam sayı kullanılmalı?",
                "range": "Hangi negatif olmayan tam sayı kullanılmalı?",
                "direction": "Karşılaştırmanın yönü değişsin mi?",
                "percentage": "Yüzde kaç değişsin?",
                "target": "Hangi işlev seçilsin?",
                "stale": f"Mevcut değer {previous}. Bu değer üzerinden devam edilsin mi?",
                "verb": "Değer artacak mı azalacak mı?",
                "unchanged": "Mevcut değer aynı kalsın mı?",
            }[reason]
        return {"ask": question, "reason": reason, "top": top, "hint": "ask"}

    if not ranked:
        return ask("target", "Which marked function?")
    choices = []
    missing_scope = False
    for entry, f, names in ranked:
        rule = RULE.fullmatch(f["rule"] or "")
        if not rule or not f["isolated"]:
            continue
        flag, join, field, operator, old = rule.groups()
        for alias in set(names):
            # Handle both the human term and an explicit, stable ID.
            match = re.search(r"(?<![\w:])" + re.escape(alias) + r"(?!\w)", query)
            if not match:
                continue
            rest = query[: match.start()] + "@" + query[match.end() :]
            if rest.count("@") != 1:
                continue
            scope = None
            if flag:
                expected = ("" if join == "&" else "!") + normalize(flag)
                # A guard named premium can also be expressed as a customer group.
                if join == "&":
                    prefix = re.match(
                        rf"^(?:{re.escape(expected)} müşterilerin |sadece {re.escape(expected)} müşteriler için |only for {re.escape(expected)} customers,? )",
                        rest,
                    )
                    if prefix:
                        rest = rest[prefix.end() :].replace("@", "@ (only " + expected + ")", 1)
                explicit = re.match(
                    r" (?:\((?:only|sadece) ([!\w]+)\)|(?:only|sadece) ([!\w]+))(?= |$)",
                    rest[rest.index("@") + 1 :],
                )
                if not explicit or (explicit[1] or explicit[2]) != expected:
                    missing_scope = True
                    continue
                rest = rest[: rest.index("@") + 1] + rest[rest.index("@") + 1 + explicit.end() :]
                scope = f"{flag}={str(join == '&').lower()}"
            action = parse_action(rest)
            if action:
                choices.append((entry, f, scope, field, operator, int(old), action))
    if missing_scope and choices:
        return ask("target", "Which marked function?")
    if len(choices) != 1:
        if missing_scope and not choices:
            return ask("scope", "Which guard value should change?")
        if len(top) > 1 and (len(choices) > 1 or re.search(r"\b(or|veya)\b", query)):
            return ask("target", "Which target: " + " / ".join(top) + "?")
        return ask("request", "What exact operation, amount and scope?")
    entry, f, scope, field, operator, old, action = choices[0]
    new = calculate(old, operator, entry["unit"], action)
    if isinstance(new, str):
        return ask(
            new,
            {
                "unit": "Which compatible unit?",
                "rounding": "Which exact integer after rounding?",
                "range": "Which nonnegative Int limit?",
                "stale": f"Current limit is {old}. Use it as the starting value?",
                "verb": "Should the limit increase or decrease?",
                "direction": "Should the comparison direction change?",
                "percentage": "Which relative percentage?",
            }[new],
            old,
        )
    if new == old:
        return ask("unchanged", f"Keep the existing cutoff {old}?")
    spec = f"{field}{operator}{new}"
    plan = json.loads(tool("goal", entry["id"], spec, "--strict", "--json", "--tests"))
    require(plan["strict"] and plan["proofs"] == 1 and len(plan["edits"]) == 1, "E_UNPROVEN")

    # Cross-check the transition and both sides of the guard independently.
    def accepts(n, bound, active):
        if not active:
            return join == "|"
        return {"<": n < bound, "<=": n <= bound, ">": n > bound, ">=": n >= bound}[operator]

    witness = None
    for row in plan["tests"]:
        values = dict(v.split("=") for v in row["input"].split(","))
        active = not scope or scope in row["input"].split(",")
        x = int(values[field])
        for before, bound in (("before", old), ("after", new)):
            require(row[before] == str(accepts(x, bound, active)).lower(), "E_DISAGREE")
        if row["before"] != row["after"] and witness is None:
            witness = row
    require(witness, "E_WITNESS")
    return {
        "target": entry["id"],
        "name": f["name"],
        "top": top,
        "op": action[0],
        "amount": action[1],
        "from_unit": action[2],
        "unit": entry["unit"],
        "old": old,
        "new": new,
        "scope": scope,
        "goal": spec,
        "proof": "threshold",
        "checks": len(plan["tests"]),
        "witness": witness,
        "revision": plan["revision"],
        "hint": f"{f['name']}={new}",
    }


def request_mode(mode, items, db, tool, dna, require, dump, key, size, encoding):
    # This transaction also covers the enclosing session budget and reply cap.
    def terms():
        return {
            ident: (unit, json.loads(labels))
            for ident, unit, labels in db.execute("SELECT id,unit,labels FROM terms ORDER BY id")
        }

    glossary = terms()
    if mode == "terms":
        require(not items)
        return dump(glossary)
    if mode == "term":
        require(3 <= len(items) <= 10)
        ident, unit, *labels = items
        require(ident.startswith("@id:") and ident[4:] in dna["ids"], "E_ID")
        require(unit in UNITS, "E_UNIT")
        labels = list(map(normalize, labels))
        require(all(0 < len(x) <= 96 and re.fullmatch(r"[\w -]+", x) for x in labels), "E_LABEL")
        require(ident not in glossary and len(glossary) < 256, "E_EXISTS")
        reserved = {alias for _, aliases in glossary.values() for alias in aliases}
        reserved.update(normalize(v[1]) for k, v in dna["ids"].items() if k != ident[4:])
        require(
            not reserved.intersection(labels) and len(labels) == len(set(labels)), "E_COLLISION"
        )
        db.execute("INSERT INTO terms VALUES(?,?,?)", (ident, unit, dump(labels)))
        return "recorded " + ident
    if mode == "unterm":
        require(len(items) == 1 and items[0] in glossary, "E_ID")
        db.execute("DELETE FROM terms WHERE id=?", items)
        return "removed " + items[0]
    if mode == "economy":
        require(len(items) == 1)
        stats = {}
        for style, calls, passed, total in db.execute(
            "SELECT style,calls,passed,total FROM economy WHERE model=? AND unit=?",
            (items[0], encoding),
        ):
            stats[style] = {
                "calls": calls,
                "matched": passed,
                "total": total,
                "per_match": total / passed if passed else None,
            }
        return dump({"model": items[0], "unit": encoding, "styles": stats})

    at = key(dump([dna["revision"], glossary]))
    if mode in ("rank", "understand"):
        require(len(items) == 1 and 0 < len(items[0]) <= 1024, "E_QUERY")
        query = normalize_query(items[0])
        manual = json.loads(tool("intent", "manual"))
        functions = manual["functions"]
        require(functions, "E_NAME")
        if mode == "rank" and "=>" in query:
            # Search on checked behavior without loading top-level code.
            point, sep, expected = items[0].partition("=>")
            require(sep and expected in ("true", "false") and len(functions) <= 32, "E_QUERY")
            results = []
            for f in functions:
                if not f["isolated"] or not f["rule"]:
                    continue
                params = f["signature"].partition("(")[2].partition(")")[0].split(",")
                if sorted(x.split(":")[0] for x in params) != sorted(
                    x.split("=")[0] for x in point.split(",")
                ):
                    continue
                ident = "@id:" + f["target"]
                if tool("intent", "run", ident, point) == expected:
                    results.append({"id": ident, "rule": f["rule"], "why": items[0]})
            return dump({"top": results[:3], "matches": len(results)})
        ranked = ranks(query, functions, glossary, dna)
        if mode == "rank":
            return dump({"top": [r[0] for r in ranked[:3]]})
        result = evaluate(query, ranked, tool, require)
        if "ask" in result:
            return dump(result)
        require(json.loads(tool("memory", "dna"))["revision"] == dna["revision"], "E_STALE")
        ref = key(dump([at, query, result]))
        db.execute(
            "INSERT OR IGNORE INTO proposals(ref,stamp,view) VALUES(?,?,?)", (ref, at, dump(result))
        )
        db.execute(
            "DELETE FROM proposals WHERE rowid NOT IN (SELECT rowid FROM proposals ORDER BY rowid DESC LIMIT 128)"
        )
        return dump({**result, "ref": ref})

    require(len(items) == (1 if mode == "relay" else 2))
    ref = items[0]
    row = db.execute(
        "SELECT stamp,view,history,pending FROM proposals WHERE ref=?", (ref,)
    ).fetchone()
    require(row, "E_REF")
    stamp, view, history, pending = row
    require(at == stamp, "E_STALE")
    plan = json.loads(view)
    attempts = json.loads(history)
    if mode == "relay":
        return dump(
            {k: plan[k] for k in ("target", "goal", "scope", "revision")}
            | {
                "ref": ref,
                "failed": [v for v in attempts if v != plan["hint"]],
                "matched": plan["hint"] in attempts,
            }
        )
    require(plan["hint"] not in attempts and len(attempts) < 2, "E_CLOSED")
    if mode == "brief":
        model = items[1]
        require(re.fullmatch(r"[\w./:-]{1,96}", model), "E_MODEL")
        if pending:
            saved = json.loads(pending)
            require(saved["model"] == model and saved["unit"] == encoding, "E_PENDING")
            return dump(saved)
        base = plan["hint"]
        scope = plan["scope"] or "*"
        options = {
            "short": base,
            "scope": f"{base} if {scope}",
            "example": f"{base} if {scope} {dump(plan['witness'])}",
        }
        history_by_style = {
            style: (passed, total)
            for style, passed, total in db.execute(
                "SELECT style,passed,total FROM economy WHERE model=? AND unit=?", (model, encoding)
            )
        }

        def price(style):
            passes, total = history_by_style.get(style, (0, 0))
            return (total + size(options[style]) + size(base)) / (passes + 1)

        style = min(options, key=price)
        current = {"model": model, "unit": encoding, "style": style, "prompt": options[style]}
        db.execute("UPDATE proposals SET pending=? WHERE ref=?", (dump(current), ref))
        return dump(current)

    require(mode == "retry" and pending, "E_BRIEF")
    current = json.loads(pending)
    require(current["unit"] == encoding, "E_TOKENIZER")
    answer = items[1]
    require(0 < len(answer) <= 256, "E_ANSWER")
    require(answer not in attempts, "E_REPEAT")
    matched = answer == plan["hint"]
    amount = size(current["prompt"]) + size(answer)
    db.execute(
        """INSERT INTO economy VALUES(?,?,?,1,?,?)
      ON CONFLICT(model,unit,style) DO UPDATE SET calls=calls+1,
      passed=passed+excluded.passed,total=total+excluded.total""",
        (current["model"], encoding, current["style"], int(matched), amount),
    )
    attempts.append(answer)
    db.execute("UPDATE proposals SET history=?,pending=NULL WHERE ref=?", (dump(attempts), ref))
    if matched:
        return dump({"matched": True, "revision": plan["revision"]})
    name, _, value = answer.partition("=")
    report = {"matched": False, "retry": len(attempts) < 2}
    if name != plan["name"]:
        report.update(error="target", expected=plan["name"])
    elif re.fullmatch("[0-9]{1,19}", value) and int(value) != plan["new"] and int(value) < 2**63:
        field, operator, desired = RULE.fullmatch(plan["goal"]).groups()[2:]
        a, b = int(desired), int(value)
        x = min(a, b) + (operator in ("<=", ">"))
        expected = (a > b) if operator.startswith("<") else (a < b)
        report.update(
            error="limit",
            scope=plan["scope"],
            input={field: x},
            expected=expected,
            actual=not expected,
        )
    else:
        report.update(error="format", expected="name=integer")
    return dump(report)
