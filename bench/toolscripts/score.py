"""score.py USAGE.json [ROOT]: checks each session's answer (its workspace's answer.txt) and the
changes it made against tasks.py, and joins the usage numbers ({name: [tokens, tool_uses, ms]})."""
import json, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import tasks

T = Path(sys.argv[2] if len(sys.argv) > 2 else "/tmp/ts")
usage = json.loads(Path(sys.argv[1]).read_text())
out = []
for name, (tok, tools, ms) in sorted(usage.items()):
    task, arm = name.rsplit("-", 1)
    saved = T / "ws" / name / "answer.txt"
    reply = saved.read_text() if saved.exists() else ""
    lines = [l.strip().strip("`") for l in reply.split("ANSWER:")[-1].strip().splitlines()]
    want = tasks.answer(task)
    answer_ok = lines[:len(want)] == want
    state = T / "ws" / name / ".state.jsonl"
    changes = [json.loads(l) for l in state.read_text().splitlines()] if state.exists() else []
    key = lambda c: json.dumps(c, sort_keys=True)
    changes_ok = sorted(map(key, changes)) == sorted(map(key, tasks.expected_changes(task)))
    log = T / f"log-{name}.jsonl"
    calls = len(log.read_text().splitlines()) if log.exists() else 0
    runs = T / f"runs-{name}"
    out.append({"session": name, "task": task, "arm": arm[0], "answer_ok": answer_ok, "changes_ok": changes_ok, "tokens": tok, "agent_steps": tools,
                "seconds": round(ms / 1000, 1), "tool_calls_at_server": calls, "runs": len(runs.read_text().splitlines()) if runs.exists() else 0})
    print(out[-1])
json.dump(out, open(HERE / "results.json", "w"), indent=1)
