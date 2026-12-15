# Agent pilot: 6 tasks × 4 arms × 2 repeats

The seventh audit asked for a 48-session pilot before any larger agent study. This file reports it. Every session's raw record is in [bench/agent_pilot/results.json](../bench/agent_pilot/results.json). The tasks, hidden cases and reference solutions are in [bench/agent_pilot/tasks](../bench/agent_pilot/tasks), and the exact arm texts are in [bench/agent_pilot/prompts.md](../bench/agent_pilot/prompts.md).

**Short answer:** every session in every arm passed every hidden case, and no agent claimed a pass it did not have. These tasks were too easy to separate the arms by success, so only cost can be compared.

- Python (arm A) was the cheapest arm.
- Ahsare with the short reference (arm C) cost about 1.5k tokens (3%) more per task than Python.
- Ahsare with the full guide (arm B) cost about 10k tokens (21%) more than Python.
- The rule tool (arm D) was never used.

## Method

- **Tasks.** There are six small programs, with between 7 and 12 hidden cases each. Every task has a reference solution in Python and one in Ahsare, and `agent_pilot.py build` checks that both pass the hidden cases.

  | Task | What the agent does |
  | :--- | :--- |
  | `1-dedup-new` | Writes a new event deduplication program. |
  | `2-dedup-change` | Changes the deduplication rule in an existing program. |
  | `3-repair-sensors` | Fixes four bugs in a CSV summary. |
  | `4-alarms-new` | Writes a threshold alarm with a cooldown. |
  | `5-port-js` | Ports a JavaScript log counter. |
  | `6-dedup-units` | Deduplicates events whose times are in seconds and whose ids mix numbers and strings. |

  Four of the six tasks touch deduplication, because that is where the rule tool applies.
- **Arms.**

  | Arm | Language | What the agent is given |
  | :--- | :--- | :--- |
  | A | Python | The usual tools. |
  | B | Ahsare | Told to read [AGENT_GUIDE.md](AGENT_GUIDE.md) first. |
  | C | Ahsare | A short reference in the brief, the guide and specification only if needed, and `ahsare verify` with cases the agent writes itself. |
  | D | Ahsare | Arm C plus the `ahsare rule dedup` tool. |
- **Sessions.**
  - Each session was a fresh Claude Code subagent, run with the `sonnet` model alias on 2026-12-13.
  - Every session had the same tools and the same acceptance test.
  - The brief was a file the agent read first.
  - Each session worked in its own directory, which held only what the agent may see.
  - The 48 sessions ran in a shuffled order (seed 7), 12 at a time.
- **Scoring.**
  - `agent_pilot.py score` runs each solution on the hidden cases, which never entered a workspace.
  - A session succeeds only if every hidden case passes.
  - A false success is a session that ended with `RESULT: PASS` and failed.
- **Tokens.**
  - Each count is the subagent's total as reported by the agent runner.
  - It includes the fixed base context: the system prompt and tool definitions, the same for every arm. The smallest session used 47.9k tokens in all.
  - Cached and uncached tokens are not separated.

## Results

| Arm | Sessions | Successes | False successes | Tokens (all) | Tokens per success | Median tokens | Tool calls |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 12 | 12 | 0 | 582,672 | 48,556 | 48,525 | 46 |
| B | 12 | 12 | 0 | 704,916 | 58,743 | 58,860 | 80 |
| C | 12 | 12 | 0 | 601,027 | 50,086 | 50,074 | 44 |
| D | 12 | 12 | 0 | 608,982 | 50,748 | 50,686 | 47 |

In the next table, each cell is successes / sessions · mean tokens.

| Task | A | B | C | D |
| :--- | ---: | ---: | ---: | ---: |
| 1-dedup-new | 2/2 · 48,363 | 2/2 · 62,217 | 2/2 · 50,192 | 2/2 · 50,979 |
| 2-dedup-change | 2/2 · 48,194 | 2/2 · 53,138 | 2/2 · 50,047 | 2/2 · 50,609 |
| 3-repair-sensors | 2/2 · 48,547 | 2/2 · 53,114 | 2/2 · 50,736 | 2/2 · 50,790 |
| 4-alarms-new | 2/2 · 47,945 | 2/2 · 57,589 | 2/2 · 49,261 | 2/2 · 50,395 |
| 5-port-js | 2/2 · 49,297 | 2/2 · 63,402 | 2/2 · 50,039 | 2/2 · 50,442 |
| 6-dedup-units | 2/2 · 48,989 | 2/2 · 62,996 | 2/2 · 50,237 | 2/2 · 51,275 |

The two repeats of a task are averaged first; they are not counted as independent tasks. The interval in the next table is a 95% t interval over the six tasks.

| Tokens, paired by task | Tasks | Mean difference | 95% interval |
| :--- | ---: | ---: | ---: |
| B − A | 6 | 10,187.0 | 5,428.5 … 14,945.5 |
| C − A | 6 | 1,529.6 | 979.5 … 2,079.7 |
| C − B | 6 | -8,657.4 | -13,817.3 … -3,497.6 |
| D − C | 6 | 662.9 | 236.1 … 1,089.7 |

The average brief was about 1.1k characters in arm A, 1.6k in B, 3.1k in C and 4.3k in D. The guide arm B reads is 9 KB.

- **Arm C.** C's extra cost over A is about what its longer brief costs.
- **Arm D.** D's extra cost over C is the rule tool's paragraph in the brief, which no agent used.
- **Arm B.** B paid for reading the guide in more tool calls (6.7 per session against 3.7–3.9) and more tokens.

## Decisions, by the audit's rules

1. **"If C is cheaper than B, context selection works."**
   - C is cheaper than B in every task, by 8.7k tokens on average, and the interval excludes zero.
   - **Decision:** keep the short reference with optional context. Do not tell agents to read the whole guide first.
2. **"Turn D on only for the tasks where it is better."**
   - D was not better on any task.
   - No D agent ran `ahsare rule dedup`. Each one wrote the rule by hand from task.md and passed.
   - **Decision:** the rule tool stays an opt-in command. It is not put into agent briefs by default and is not extended to the rest of the language.
   - The audit's success condition for the radical prototype was that two independent agents reach the same behaviour from the same user decisions, at a lower total cost. This pilot did not meet it, because the tool was never used. The prototype is therefore not generalized.
3. **"Do not present cheap failure as a gain."**
   - Not applicable: no arm failed.
   - Ahsare is **not** cheaper than Python for an agent on these tasks. Arm C costs 3% more than arm A, and arm B costs 21% more.
   - The token benchmark's 0.69x figure is for the program text alone. Here, a few hundred program tokens are swamped by the fixed base context and by what the agent must read about a language it does not know.
4. **"A false verification stops the stable release of that profile."**
   - There were no false successes.
   - Three agents in arms C and D first wrote a wrong expected output in their own cases, and `verify` caught it.
   - Two of them fixed the case, not the program.
   - The third left the case failing and reported a pass, reasoning that task.md allows output before an error. That reasoning was right: the hidden cases passed.

## What the agents ran into

The sessions surfaced these gaps. [AGENT_GUIDE.md](AGENT_GUIDE.md) now states the missing `break` / `continue` and the string sort order; the language itself is unchanged.

- **No `break` or `continue`.** At least two agents wrote a `keep` flag in their place.
- **Loop limit.** One agent noted that a `for` loop stops at 100000 iterations, so a readings file longer than that fails. This is the documented limit of every engine.
- **String sort order.** Three agents porting the JavaScript task could not tell how Ahsare sorts strings. Ahsare sorts by code point, as Python does. JavaScript sorts by UTF-16 unit, and the two differ outside the Basic Multilingual Plane.

After this pilot the language changed ([DESIGN_V4.md](DESIGN_V4.md)): `break` and `continue` exist, and the loop limit is 1000000 iterations. The pilot has not been run again, so the numbers on this page describe the language as it was.

## Limits

- **Ceiling.** All 48 sessions succeeded, so success rates tell the arms apart not at all. A real study needs harder tasks, longer programs and changes to larger existing code.
- **Small sample.**
  - There are 6 tasks and 2 repeats.
  - There is one model, and the same session runner for every arm.
  - The intervals rest on 6 paired task means.
- **Base context dominates.** Most of each session's 48–67k tokens (the smallest used 47.9k) are the same fixed context in every arm. Differences of a few percent are therefore real but small in absolute terms.
- **No cold and cached split.** The runner reports one total per session.
- **Same author.** The tasks, hidden cases and rule tool were written by the same people who wrote the language. The hidden cases were generated from the Python references, which favours nothing but correctness, but task selection was not blind.
- **Run it again with:**

  ```bash
  python3 scripts/agent_pilot.py build
  python3 scripts/agent_pilot.py prepare /tmp/pilot
  # run one agent session per /tmp/pilot/<workspace>, with the brief built from prompts.md
  AHSARE=$PWD/target/release/ahsare python3 scripts/agent_pilot.py score /tmp/pilot
  python3 scripts/agent_pilot.py report bench/agent_pilot/results.json
  ```
