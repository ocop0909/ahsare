"""Entry point appended to request.py by the CLI. Runs in isolated Python."""

import hashlib
import sqlite3
import subprocess
import sys
from pathlib import Path


def offline(event, _args):
    if event.startswith("socket."):
        raise RuntimeError("E_OFFLINE")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def tool(*args):
    require(args[0] in ("intent", "memory", "goal"), "E_TOOL")
    p = subprocess.run(
        [sys.argv[1], *args],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        encoding="utf-8",
        timeout=60,
        check=False,
    )
    if p.returncode:
        reason = p.stderr.strip()
        try:
            reason = json.loads(reason)["message"]
        except (ValueError, KeyError, TypeError):
            pass
        raise ValueError(reason[:512] or "E_TOOL")
    return p.stdout


def vocabulary(path):
    require(not path.is_symlink(), "E_MEMORY path")
    if not path.exists():
        return {}
    db = sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True, timeout=3)
    try:
        db.execute("PRAGMA trusted_schema=OFF")
        if not db.execute(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='terms'"
        ).fetchone():
            return {}
        result = {}
        for ident, unit, labels in db.execute(
            "SELECT id,unit,labels FROM terms ORDER BY id LIMIT 257"
        ):
            labels = json.loads(labels)
            require(
                isinstance(ident, str)
                and unit in UNITS
                and isinstance(labels, list)
                and 1 <= len(labels) <= 8
                and len(result) < 256
                and all(
                    isinstance(s, str) and 0 < len(s) <= 96 and re.fullmatch(r"[\w -]+", s)
                    for s in labels
                ),
                "E_TERMS",
            )
            result[ident] = (unit, labels)
        return result
    finally:
        db.close()


def translate():
    terms = vocabulary(Path(sys.argv[2]))
    glossary = hashlib.sha256(json.dumps(terms, sort_keys=True).encode()).hexdigest()
    dna = json.loads(tool("memory", "dna"))
    manual = json.loads(tool("intent", "manual"))
    rows = []
    for index, text in enumerate(sys.argv[3:], 1):
        require(0 < len(text) <= 1024, "E_QUERY")
        query = normalize_query(text)
        ranked = ranks(query, manual["functions"], terms, dna)
        plan = evaluate(query, ranked, tool, require)
        if "ask" in plan:
            return {
                "question": {
                    "row": index,
                    "ask": plan["ask"],
                    "reason": plan["reason"],
                    "top": plan["top"],
                },
                "steps": [],
                "glossary": glossary,
            }
        rows.append({k: plan[k] for k in ("target", "scope", "goal", "new", "revision")})
    return {"steps": rows, "glossary": glossary}


if __name__ == "__main__":
    sys.addaudithook(offline)
    try:
        print(json.dumps(translate(), ensure_ascii=False))
    except (ValueError, RuntimeError) as e:
        sys.exit(str(e))
    except (sqlite3.Error, TypeError, KeyError, OSError, subprocess.TimeoutExpired):
        sys.exit("E_LOCAL translation failed")
