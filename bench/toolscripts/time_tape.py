#!/usr/bin/env python3
"""time_tape.py <ahsare> [delay_ms] [out.json]: what a second run of a script costs
(docs/DESIGN_V17.md), for the Ahsare scripts in `scripts/` against the benchmark server with
a delay per call.

- `live`: `ahsare run --tools desk.json --record <tape>`, read-ahead on.
- `replay`: `ahsare run --replay <tape>`: no server is started.
- `gateway`: the script through `ahsare mcp --tools desk.json`, then the same script with one
  more line (a reworked script): the second run is given what the first one read.

Seconds are the median of three; calls are what the server got. Changes are planned."""
import json, os, statistics, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
exe = os.path.abspath(sys.argv[1])
delay = sys.argv[2] if len(sys.argv) > 2 else "100"
out = sys.argv[3] if len(sys.argv) > 3 else None


def lines(path):
    try:
        with open(path, encoding="utf-8") as f:
            return sum(1 for _ in f)
    except FileNotFoundError:
        return 0


def env(log):
    e = dict(os.environ, DESK_DELAY_MS=delay, DESK_LOG=log, PYTHONPATH=HERE)
    e.pop("AHSARE_TOOLS", None)
    e.pop("AHSARE_TOOLS_PARALLEL", None)
    return e


def timed(cmd, log):
    start = time.time()
    p = subprocess.run(cmd, cwd=HERE, capture_output=True, text=True, env=env(log))
    return time.time() - start, p.stdout, p.returncode


class Gateway:
    def __init__(self, log):
        self.p = subprocess.Popen([exe, "mcp", "--tools", "desk.json"], cwd=HERE, env=env(log),
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.n = 0
        self.ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                "clientInfo": {"name": "time_tape", "version": "0"}})

    def ask(self, method, params):
        self.n += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params}) + "\n")
        self.p.stdin.flush()
        return json.loads(self.p.stdout.readline())["result"]

    def run(self, code):
        start = time.time()
        r = self.ask("tools/call", {"name": "ahsare_run", "arguments": {"code": code}})
        return time.time() - start, r["content"][0]["text"], r.get("isError", False)

    def close(self):
        self.p.stdin.close()
        self.p.wait()


def body(text):
    """A gateway answer without its last line, which says how the calls were answered."""
    return text.rsplit("\n[", 1)[0]


rows = []
for name in sorted(n for n in os.listdir(os.path.join(HERE, "scripts")) if n.endswith(".ahs")):
    path = os.path.join("scripts", name)
    with open(os.path.join(HERE, path), encoding="utf-8") as f:
        code = f.read()
    live, replay, first, second = [], [], [], []
    row = {"script": name}
    for _ in range(3):
        with tempfile.TemporaryDirectory() as tmp:
            log, tape = os.path.join(tmp, "log"), os.path.join(tmp, "run.tape")
            t, printed, status = timed([exe, "run", "--tools", "desk.json", "--record", tape, path], log)
            live.append(t)
            row["live_calls"] = lines(log)
            os.remove(log)
            t, again, status2 = timed([exe, "run", "--replay", tape, path], log)
            replay.append(t)
            row["replay_calls"] = lines(log)
            row["replay_same_output"] = (printed, status) == (again, status2)
            row["tape_bytes"] = os.path.getsize(tape)
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, "log")
            gw = Gateway(log)
            t, text1, err1 = gw.run(code)
            first.append(t)
            row["gateway_first_calls"] = lines(log)
            t, text2, err2 = gw.run(code + "\nprint(\"reworked\")\n")
            second.append(t)
            row["gateway_second_calls"] = lines(log) - row["gateway_first_calls"]
            row["gateway_same_output"] = (not err1 and not err2
                                          and body(text2).startswith(body(text1).split("--- planned")[0].rstrip("\n")))
            gw.close()
    for key, values in (("live_s", live), ("replay_s", replay),
                        ("gateway_first_s", first), ("gateway_second_s", second)):
        row[key] = round(statistics.median(values), 3)
    rows.append(row)
    print(row, flush=True)
if out:
    with open(out, "w", encoding="utf-8") as f:
        json.dump({"delay_ms": int(delay), "rows": rows}, f, indent=1)
        f.write("\n")
