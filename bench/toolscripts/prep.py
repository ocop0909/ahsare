"""prep.py AHSARE_BINARY RUNS [ROOT [TASKS [ARMS]]]: makes ROOT (default /tmp/ts) with one workspace
and one brief per task, arm and run; TASKS and ARMS are comma-separated names and letters. Arms: D = direct tool calls, one per step (what an agent does today); P = the agent writes
a Python script that calls the tools; A = the agent writes an Ahsare tool script."""
import json, os, shutil, stat, subprocess, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import tasks

AHSARE, RUNS = sys.argv[1], int(sys.argv[2])
T = Path(sys.argv[3] if len(sys.argv) > 3 else "/tmp/ts")
ONLY = sys.argv[4].split(",") if len(sys.argv) > 4 else list(tasks.TASKS)
ARMS = sys.argv[5] if len(sys.argv) > 5 else "DPA"
if T.exists():
    shutil.rmtree(T)
(T / "briefs").mkdir(parents=True)
for f in ("server.py", "desk.py", "desk_cli.py"):
    shutil.copy(HERE / f, T / f)
shutil.copy(AHSARE, T / "ahsare")
guide = subprocess.run([str(T / "ahsare"), "tools", "--guide"], capture_output=True, text=True, check=True).stdout
listing = subprocess.run([str(T / "ahsare"), "tools", str(HERE / "desk.json")], capture_output=True, text=True, check=True, cwd=HERE).stdout
sys.path.insert(0, str(T))
import desk
stubs_full = []
for line, t in zip(desk.stubs().splitlines(), desk.TOOLS):
    mark = "" if t.get("annotations", {}).get("readOnlyHint") else "CHANGES. "
    stubs_full.append(line.split("  # ")[0] + "  # " + mark + t["description"])
stubs = "\n".join(stubs_full)
mcp_list = json.dumps({"tools": desk.TOOLS}, indent=1)

COMMON = """You are one session of a controlled experiment. You work for a company's back office. Its system can only be reached through the tools described below.

Task: {TASK}

- Work only inside {WS}; do not open other files on this machine and do not search the filesystem.
- Do not call any mcp__hearthbot__ tools and do not start other agents.
- Use at most 250 tool calls.
- When you have the answer, write the answer lines, exactly as the task asks and nothing else, to {WS}/answer.txt with one Write call.
- Your final reply: a line `ANSWER:` and then the same answer lines. After them, two sentences on what cost you the most steps.
"""
ARM = {
"D": """How you reach the tools: you are an agent whose only ability is calling these tools one at a time, as an MCP client lets a model do. One call is one command: `{WS}/desk <tool> '<JSON arguments>'`, which prints the tool's result. One `desk` command per Bash call, and nothing else in it: no scripts, no shell loops, no pipes, no jq, grep, python or other programs, no files. You may send several Bash calls in one step. Do the reading and the arithmetic yourself.

The tools, as the client lists them:

{MCP}
""",
"P": """How you reach the tools: write a Python 3 script (standard library only) in {WS}/main.py that calls the tools as functions of the module `desk`, and run it with `{WS}/py main.py`. Only what the script prints comes back to you, so compute in the script. Each tool returns the decoded JSON result (dicts and lists) and raises `desk.ToolError` when the tool reports an error. You may run scripts as often as you like, but reach the tools only from Python scripts run this way. A tool marked CHANGES acts at once.

```python
import desk
page = desk.search_customers(city="Izmir")
```

The tools:

{STUBS}
""",
"A": """How you reach the tools: write an Ahsare tool script in {WS}/main.ahs and run it with `{WS}/ahs main.ahs`. Only what the script prints comes back to you, so compute in the script. You may run scripts as often as you like, but reach the tools only from Ahsare scripts run this way. A tool marked CHANGES is only planned by a plain run: `{WS}/ahs --plan plan.json main.ahs` writes the plan and shows it, and `{WS}/ahs --apply plan.json main.ahs` then carries out exactly those changes.

Ahsare is a small scripting language. This is all of it you need:

{GUIDE}
The tools:

{LISTING}
""",
}

def write(path, text):
    path.write_text(text)
    path.chmod(path.stat().st_mode | stat.S_IEXEC)

for task, text in tasks.TASKS.items():
    if task not in ONLY:
        continue
    for arm in ARMS:
        for run in range(1, (1 if arm == "D" else RUNS) + 1):
            name = f"{task}-{arm}{run}"
            ws = T / "ws" / name
            ws.mkdir(parents=True)
            env = f'DESK_STATE="{ws}/.state.jsonl" DESK_LOG="{T}/log-{name}.jsonl"'
            if arm == "D":
                write(ws / "desk", f'#!/bin/bash\necho run >> "{T}/runs-{name}"\n{env} exec python3 "{T}/desk_cli.py" "$@"\n')
            elif arm == "P":
                write(ws / "py", f'#!/bin/bash\necho run >> "{T}/runs-{name}"\ncd "{ws}" && {env} PYTHONPATH="{T}" exec python3 "$@"\n')
            else:
                (ws / ".desk.json").write_text(json.dumps({"mcpServers": {"desk": {"command": "python3", "args": [str(T / "server.py")],
                    "env": {"DESK_STATE": f"{ws}/.state.jsonl", "DESK_LOG": f"{T}/log-{name}.jsonl"}}}}))
                write(ws / "ahs", f'#!/bin/bash\necho run >> "{T}/runs-{name}"\ncd "{ws}" && exec "{T}/ahsare" run --tools "{ws}/.desk.json" --sandbox --no-return-value "$@"\n')
            brief = (COMMON + "\n" + ARM[arm]).replace("{TASK}", text).replace("{WS}", str(ws))
            brief = brief.replace("{MCP}", mcp_list).replace("{STUBS}", stubs).replace("{GUIDE}", guide).replace("{LISTING}", listing)
            (T / "briefs" / f"{name}.md").write_text(brief)
            print(name, len(brief))
