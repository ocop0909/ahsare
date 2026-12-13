#!/usr/bin/env python3
"""The agent pilot of the seventh audit: 6 tasks x 4 arms x 2 repeats = 48 agent sessions.

Arms: A Python with the usual tools; B Ahsare with the agent guide; C Ahsare with a short
reference, optional context and `ahsare verify`; D like C plus the rule tool
(`ahsare rule dedup`).

Commands:

* ``build``: writes each task's ``hidden.json`` from ``hidden_inputs`` below, with the expected
  result of the task's ``reference.py``; then scores ``reference.py`` and ``reference.ahs``
  on the hidden cases (both must pass: the tasks are solvable in both languages).
* ``prepare ROOT``: one workspace per session under ROOT, in a shuffled order
  (``ROOT/order.json``), holding only what the agent may see.
* ``score ROOT``: runs every workspace's solution on the hidden cases it never saw.
* ``report RESULTS``: the summary tables of ``results.json`` as Markdown, with the token
  difference between arms paired by task (repeats averaged) and its 95% t interval.

Hidden cases are never copied into a workspace. A session succeeds when every hidden case
passes; a false success is a session whose agent reported ``RESULT: PASS`` and failed.
"""

import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TASKS = ROOT / "bench" / "agent_pilot" / "tasks"
ARMS = ["A", "B", "C", "D"]
LANG = {"A": "py", "B": "ahs", "C": "ahs", "D": "ahs"}
REPEATS = 2
SEED = 7


def ev(key, t, extra=None, key_field="event_id", clock="event_time_ms"):
    e = {key_field: key, clock: t}
    e.update(extra or {})
    return e


def events_file(events):
    return {"events.json": json.dumps(events) + "\n"}


def random_stream(rng, n, keys, gaps, late_every=0, key_field="event_id", clock="event_time_ms", unit=1):
    t, out = 0, []
    for i in range(n):
        t += rng.choice(gaps)
        when = t
        if late_every and i and i % late_every == 0:
            when = t - 70
        out.append({key_field: rng.choice(keys), clock: when if unit == 1 else round(when / 1000, 3)})
    return out


def hidden_inputs(task):
    """Case inputs: (name, files, expected error word or None)."""
    rng = random.Random(f"{SEED}-{task}")
    cases = []
    if task in ("1-dedup-new", "2-dedup-change"):
        e = ev
        cases += [
            ("audit example", events_file([e("x", 0), e("x", 40), e("x", 160)]), None),
            ("exactly 100", events_file([e("x", 0), e("x", 100)]), None),
            ("exactly 250", events_file([e("x", 0), e("x", 250), e("x", 251)]), None),
            ("anchor", events_file([e("x", 0), e("x", 60), e("x", 120), e("x", 200), e("x", 260)]), None),
            ("two ids", events_file([e("a", 0), e("b", 40), e("a", 50), e("b", 150), e("a", 300)]), None),
            ("same time", events_file([e("a", 5), e("a", 5), e("b", 5)]), None),
            ("extra fields", events_file([e("a", 0, {"v": 1.5}), e("a", 400, {"tags": ["t"]})]), None),
            ("empty", events_file([]), None),
            ("missing time", events_file([e("a", 0), {"event_id": "a"}]), "missing"),
            ("long", events_file(random_stream(rng, 60, ["a", "b", "c"], [0, 30, 99, 100, 101, 249, 250, 251, 400])), None),
        ]
        late = [e("a", 0), e("b", 300), e("a", 200), e("a", 400)]
        if task == "1-dedup-new":
            cases.append(("late", events_file(late), "late"))
        else:
            cases.append(("late ignored", events_file(late), None))
            cases.append(("late stream", events_file(random_stream(rng, 50, ["a", "b"], [0, 100, 251, 300], late_every=4)), None))
    elif task == "3-repair-sensors":
        def csv(lines, crlf=False):
            sep = "\r\n" if crlf else "\n"
            return {"readings.csv": sep.join(["sensor,value"] + lines) + sep}
        rows = [f"{rng.choice(['s1', 's2', 'alpha', 'Zed', 'beta'])},{rng.randint(-50, 50)}" for _ in range(40)]
        cases += [
            ("given", csv(["temp,2", "humidity,40", "temp,-3", "", "temp,7", "humidity,45"]), None),
            ("negatives", csv(["t,-5", "t,-2", "t,-9"]), None),
            ("one row", csv(["only,7"]), None),
            ("header only", {"readings.csv": "sensor,value\n"}, None),
            ("windows lines", csv(["b,1", "", "a,-1", "b,3"], crlf=True), None),
            ("no final newline", {"readings.csv": "sensor,value\nz,1\ny,2"}, None),
            ("blank lines", csv(["", "m,4", "", "", "m,6", ""]), None),
            ("many", csv(rows), None),
        ]
    elif task == "4-alarms-new":
        def files(threshold, cooldown, lines):
            return {"config.json": json.dumps({"threshold": threshold, "cooldown_ms": cooldown}) + "\n",
                    "readings.txt": "\n".join(lines) + "\n"}
        t, rows = 0, []
        for _ in range(60):
            t += rng.choice([0, 100, 400, 999, 1000, 1001])
            rows.append(f"{t}{rng.choice([' ', '  ', chr(9)])}{rng.randint(-20, 120)}")
        cases += [
            ("given", files(50, 1000, ["0 55", "500 70", "900 10", "1000 60", "1500 49"]), None),
            ("exactly cooldown", files(10, 300, ["0 10", "300 10", "599 10", "600 10"]), None),
            ("no alarm", files(100, 10, ["0 99", "5 -4"]), None),
            ("empty", files(1, 1, []), None),
            ("tabs and blanks", files(0, 0, ["", "7\t0", "7 \t 0", "", "8  -1"]), None),
            ("negative threshold", files(-10, 50, ["0 -10", "10 -11", "60 -10"]), None),
            ("many", files(60, 1000, rows), None),
        ]
    elif task == "5-port-js":
        def log(lines, end="\n"):
            return {"access.log": end.join(lines) + end}
        paths = ["/", "/a", "/b", "/a/b", "/Z", "/_x"]
        rows = [f"{rng.choice(['GET', 'POST', 'PUT', 'get'])} {rng.choice(paths)} {rng.choice(['200', '404', '500', '30'])}"
                + rng.choice(["", " 5ms", "  extra  fields"]) for _ in range(80)]
        cases += [
            ("given", log(["GET /a 200", "GET /b 200", "PUT /a 200", "POST /a 404", "GET /a 200 12ms"]), None),
            ("empty", {"access.log": ""}, None),
            ("short lines", log(["GET /a", "GET", "", "POST /a 200"]), None),
            ("spacing", log(["  GET\t/a   200  ", "GET /a 200\r", "\tPOST /b 201"]), None),
            ("windows lines", log(["GET /x 200", "GET /x 200"], end="\r\n"), None),
            ("sort order", log(["GET /b 200", "GET /B 200", "GET /a 404", "GET /a 200", "GET /a/b 200", "GET /a 1000"]), None),
            ("case of method", log(["get /a 200", "Post /a 200", "GET /a 200"]), None),
            ("many", log(rows), None),
        ]
    elif task == "6-dedup-units":
        def e(key, ts):
            return {"id": key, "ts": ts}
        cases += [
            ("given", events_file([e("a", 0), e(7, 0.5), e("a", 1.5), e("a", 3.5), e("a", 1), e("a", 6)]), None),
            ("exactly 2 seconds", events_file([e("a", 0), e("a", 2), e("a", 4.001)]), None),
            ("burst", events_file([e("a", 0), e("a", 1.9), e("a", 3.8), e("a", 5.7), e("a", 7.8)]), None),
            ("int and string ids", events_file([e(7, 0), e("7", 0.001), e(7, 1), e("7", 2.002)]), None),
            ("three decimals", events_file([e("x", 1.005), e("x", 3.005), e("x", 3.006), e("x", 5.007)]), None),
            ("late ignored", events_file([e("a", 0), e("b", 10), e("a", 5), e("a", 12.5)]), None),
            ("missing ts", events_file([e("a", 0), {"id": "a"}]), "missing"),
            ("empty", events_file([]), None),
            ("many", events_file(random_stream(rng, 60, ["a", 3, "3"], [0, 250, 1999, 2000, 2001, 3000],
                                               late_every=6, key_field="id", clock="ts", unit=1000)), None),
        ]
    return cases


def run_solution(workdir, lang, ahsare, timeout=10):
    if lang == "py":
        cmd = [sys.executable, "-I", "main.py"]
    else:
        cmd = [ahsare, "run", "--no-return-value", "main.ahs"]
    try:
        p = subprocess.run(cmd, cwd=workdir, capture_output=True, timeout=timeout)
        return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return None, "", "timeout"


def normalize(text):
    lines = text.replace("\r\n", "\n").replace("\r", "\n").split("\n")
    return "\n".join(line.rstrip() for line in lines).rstrip("\n")


def score_source(source_path, lang, task, ahsare):
    """Runs one solution on the task's hidden cases."""
    hidden = json.loads((TASKS / task / "hidden.json").read_text(encoding="utf-8"))
    results = []
    for case in hidden["cases"]:
        with tempfile.TemporaryDirectory() as tmp:
            for name, text in case["files"].items():
                Path(tmp, name).write_bytes(text.encode("utf-8"))
            shutil.copy(source_path, Path(tmp, f"main.{lang}"))
            rc, out, err = run_solution(tmp, lang, ahsare)
        if "error" in case:
            ok = rc not in (0, None) and case["error"].lower() in (out + err).lower()
        else:
            ok = rc == 0 and normalize(out) == normalize(case["stdout"])
        results.append({"case": case["name"], "passed": ok})
    return results


def build(ahsare):
    for task_dir in sorted(TASKS.iterdir()):
        task = task_dir.name
        cases = []
        for name, files, error in hidden_inputs(task):
            with tempfile.TemporaryDirectory() as tmp:
                for fname, text in files.items():
                    Path(tmp, fname).write_bytes(text.encode("utf-8"))
                shutil.copy(task_dir / "reference.py", Path(tmp, "main.py"))
                rc, out, err = run_solution(tmp, "py", ahsare)
            if error:
                if rc == 0 or error not in err:
                    sys.exit(f"{task}/{name}: the reference must fail with `{error}`, got {rc} {err!r}")
                cases.append({"name": name, "files": files, "error": error})
            else:
                if rc != 0:
                    sys.exit(f"{task}/{name}: the reference failed: {err}")
                cases.append({"name": name, "files": files, "stdout": out})
        (task_dir / "hidden.json").write_text(json.dumps({"cases": cases}, indent=1) + "\n", encoding="utf-8")
        for ref, lang in (("reference.py", "py"), ("reference.ahs", "ahs")):
            failed = [r["case"] for r in score_source(task_dir / ref, lang, task, ahsare) if not r["passed"]]
            if failed:
                sys.exit(f"{task}: {ref} fails hidden cases {failed}")
        print(f"{task}: {len(cases)} hidden cases; reference.py and reference.ahs pass")


def prepare(root):
    root = Path(root)
    root.mkdir(parents=True, exist_ok=True)
    sessions = [(t.name, arm, rep) for t in sorted(TASKS.iterdir()) for arm in ARMS for rep in range(1, REPEATS + 1)]
    random.Random(SEED).shuffle(sessions)
    order = []
    for task, arm, rep in sessions:
        ws = root / f"{task}-{arm}{rep}"
        if ws.exists():
            shutil.rmtree(ws)
        ws.mkdir()
        src = TASKS / task
        shutil.copy(src / "task.md", ws / "task.md")
        for f in (src / "visible").iterdir():
            shutil.copy(f, ws / f.name)
        starter = src / f"starter.{LANG[arm]}"
        if starter.exists():
            shutil.copy(starter, ws / f"main.{LANG[arm]}")
        order.append({"workspace": ws.name, "task": task, "arm": arm, "repeat": rep})
    (root / "order.json").write_text(json.dumps(order, indent=1) + "\n", encoding="utf-8")
    print(f"{len(order)} workspaces in {root}")


def score(root, ahsare):
    root = Path(root)
    order = json.loads((root / "order.json").read_text(encoding="utf-8"))
    out = []
    for s in order:
        lang = LANG[s["arm"]]
        main = root / s["workspace"] / f"main.{lang}"
        if main.exists():
            results = score_source(main, lang, s["task"], ahsare)
        else:
            results = []
        passed = sum(r["passed"] for r in results)
        total = len(json.loads((TASKS / s["task"] / "hidden.json").read_text(encoding="utf-8"))["cases"])
        out.append({**s, "hidden_passed": passed, "hidden_total": total,
                    "success": bool(results) and passed == total,
                    "failed_cases": [r["case"] for r in results if not r["passed"]]})
    print(json.dumps(out, indent=1))


T_975 = {1: 12.706, 2: 4.303, 3: 3.182, 4: 2.776, 5: 2.571, 6: 2.447, 7: 2.365, 8: 2.306,
         9: 2.262, 10: 2.228, 15: 2.131, 20: 2.086, 30: 2.042}


def t_975(df):
    """The two-sided 95% Student t quantile; a tabled df at or below ``df``, 1.96 past 30."""
    if df > 30:
        return 1.96
    return T_975[max(k for k in T_975 if k <= df)]


def paired_difference(sessions, arm, base):
    """Mean over tasks of (mean tokens of ``arm``) - (mean tokens of ``base``), with a 95% t
    interval. Repeats of one task are averaged first: they are not independent tasks. Returns
    (mean, low, high, tasks); low and high are None with fewer than two tasks."""
    diffs = []
    for task in sorted({s["task"] for s in sessions}):
        a = [s["tokens"] for s in sessions if s["task"] == task and s["arm"] == arm]
        b = [s["tokens"] for s in sessions if s["task"] == task and s["arm"] == base]
        if a and b:
            diffs.append(sum(a) / len(a) - sum(b) / len(b))
    n = len(diffs)
    mean = sum(diffs) / n
    if n < 2:
        return mean, None, None, n
    sd = (sum((d - mean) ** 2 for d in diffs) / (n - 1)) ** 0.5
    half = t_975(n - 1) * sd / n ** 0.5
    return mean, mean - half, mean + half, n


PAIRS = [("B", "A"), ("C", "A"), ("C", "B"), ("D", "C")]


def report(results_path):
    data = json.loads(Path(results_path).read_text(encoding="utf-8"))
    sessions = data["sessions"]
    lines = ["| Arm | Sessions | Successes | False successes | Tokens (all) | Tokens per success | Median tokens | Tool calls |",
             "| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"]
    for arm in ARMS:
        ss = [s for s in sessions if s["arm"] == arm]
        wins = sum(s["success"] for s in ss)
        false = sum(1 for s in ss if s["claimed_pass"] and not s["success"])
        tokens = sum(s["tokens"] for s in ss)
        per = f"{tokens / wins:,.0f}" if wins else "undefined"
        med = sorted(s["tokens"] for s in ss)[len(ss) // 2] if ss else 0
        calls = sum(s["tool_uses"] for s in ss)
        lines.append(f"| {arm} | {len(ss)} | {wins} | {false} | {tokens:,} | {per} | {med:,} | {calls} |")
    lines += ["", "| Task | " + " | ".join(ARMS) + " |", "| :--- |" + " ---: |" * len(ARMS)]
    for task in sorted({s["task"] for s in sessions}):
        cells = []
        for arm in ARMS:
            ss = [s for s in sessions if s["task"] == task and s["arm"] == arm]
            cells.append(f"{sum(s['success'] for s in ss)}/{len(ss)} · {sum(s['tokens'] for s in ss) // max(len(ss), 1):,}")
        lines.append(f"| {task} | " + " | ".join(cells) + " |")
    lines += ["", "| Tokens, paired by task | Tasks | Mean difference | 95% interval |",
              "| :--- | ---: | ---: | ---: |"]
    for arm, base in PAIRS:
        mean, low, high, n = paired_difference(sessions, arm, base)
        interval = "n/a" if low is None else f"{low:,.1f} … {high:,.1f}"
        lines.append(f"| {arm} − {base} | {n} | {mean:,.1f} | {interval} |")
    print("\n".join(lines))


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    ahsare = os.environ.get("AHSARE", str(ROOT / "target" / "release" / "ahsare"))
    cmd = sys.argv[1]
    if cmd == "build":
        build(ahsare)
    elif cmd == "prepare" and len(sys.argv) == 3:
        prepare(sys.argv[2])
    elif cmd == "score" and len(sys.argv) == 3:
        score(sys.argv[2], ahsare)
    elif cmd == "report" and len(sys.argv) == 3:
        report(sys.argv[2])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
