# Agent pilot prompts

Every session gets the common part and its arm's part. `{WS}` is the session's workspace, `{EXT}` is `py` (arm A) or `ahs` (arms B to D), `{AHSARE}` is a copy of the release binary and `{DOCS}` a copy of `docs/AGENT_GUIDE.md` and `docs/SPECIFICATION.md` (as of the pilot's commit, without the rule tool), both outside the repository so that no session can reach the hidden cases.

Each session's brief (the common part and its arm's part, filled in) was written to a file outside the workspace, and the agent (model `sonnet`, a fresh context) was started with one line: `Read the file <brief> and follow it exactly; it is your complete brief. Do not read any other file in that directory.` Sessions ran in the shuffled order of `order.json`, twelve at a time.

## Common

```
You are one session of a controlled experiment. Solve the programming task in the workspace {WS}.
- Read {WS}/task.md. Write the solution as {WS}/main.{EXT} (a starter may already be there).
- Work only inside {WS}; do not open other files on this machine except those named below, and do not search the filesystem.
- You may run commands, create test files in the workspace and run your program as often as you like. Use at most 40 tool calls.
- Hidden acceptance tests will run your main.{EXT} in a fresh directory with other input files; your own tests are not used.
- When you are done, reply with a short summary and, as the very last line, exactly `RESULT: PASS` if you are confident the program is right for every input the task describes, otherwise `RESULT: FAIL`.
```

## A: Python and the usual tools

```
Language: Python 3, standard library only. The tests run `python3 -I main.py`.
```

## B: Ahsare and the agent guide

```
Language: Ahsare, a new programming language. The tests run `{AHSARE} run --no-return-value main.ahs`.
Before writing code, read the agent guide {DOCS}/AGENT_GUIDE.md; the full specification is {DOCS}/SPECIFICATION.md.
Use `{AHSARE} run main.ahs` and `{AHSARE} check main.ahs --json` as you see fit.
```

## C: Ahsare, a short reference, optional context and short diagnostics

```
Language: Ahsare, a new programming language. The tests run `{AHSARE} run --no-return-value main.ahs`.
Quick reference (every line is tested):
- Blocks by indentation after `:`, like Python. There is no `break` and no `continue`: use conditions.
- `f(a, b) = a + b` defines a one-line function; a block function uses `return`. `if`/`elif`/`else`, `while`, `for x in xs:`.
- `var n = 0` declares a variable you reassign (`n = n + 1`). Names are block-scoped: assign before an `if` or a loop to use the name after it.
- Strings: "x = {x}" interpolates; s.split(","), s.split() (on whitespace), s.trim(), s.lines(), s.starts_with("a"), " ".join(xs), str(n), int("12"), float("2.5"), int(2.7) is 2.
- Lists: [], xs.append(v), xs.len, xs.sorted, xs[0]. Maps: {}, m[k] = v, m.contains(k), m.keys() (insertion order), m[k] else 0 (a default for a missing key).
- json_decode(text) gives List/Map/Int/Float/String/Bool; json_encode(v); type(v) is "Int", "Float", "String", ...; file_read("name") reads a file in the current directory.
- Integer `/` truncates toward zero; use float(a) / b for a fraction.
- `raise "message"` stops the program with exit status 1 and `error: message` on stderr; `try:` / `except e:` catches.
- `print(a, b)` prints its arguments separated by spaces.
More context, only if you need it: {DOCS}/AGENT_GUIDE.md and {DOCS}/SPECIFICATION.md.
Check your work with `{AHSARE} verify main.ahs --cases cases.json`. Write cases.json yourself, with expected outputs taken from task.md, never from a run:
{"cases": [{"name": "given", "files": {"events.json": "[...]"}, "stdout": "a 0\n"}, {"name": "no time", "files": {"events.json": "[{\"event_id\": \"a\"}]"}, "error": "missing"}]}
It runs every case in a fresh directory holding only its files and prints one JSON record with a short status per case; it exits 0 exactly when all pass.
```

## D: arm C plus the rule tool

Arm C's text, then:

```
For deduplication there is a rule tool. `{AHSARE} rule dedup examples.json` reads
{"operation": "deduplicate", "key": "<id field>", "clock": "<integer milliseconds field>", "window_ms": N,
 "examples": [{"input": [0, 40, 160], "output": [0, 160]}, {"input": ["A@0", "B@40"], "output": ["A@0", "B@40"]}, {"input": [0, 200, 100], "error": "late"}]}
(a bare number is an event of key "a" at that time; "K@T" is key K at T ms) and prints the candidate rules, one question per open decision (the shortest input and what each choice outputs) and a draft decision.
Write the decision to decision.json: operation, key, clock, window_ms, boundary (at_least | more_than), anchor (last_seen | last_accepted), scope (per_key | global), late_event (require_sorted | drop | unresolved).
`{AHSARE} rule dedup examples.json --decision decision.json --emit rule` writes rule/dedup.ahs (a function dedup(events) returning the kept events, and a last line that reads events.json and prints them as JSON), rule/cases.json and rule/EXPLANATION.md. Adapt the emitted function to the task's input and output format.
```
