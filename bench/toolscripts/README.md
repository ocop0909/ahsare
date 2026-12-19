# Tool-script benchmark

What it costs a model to do a job through tools in three ways: calling the tools one at a time, writing a Python script that calls them, and writing an Ahsare tool script (`docs/DESIGN_V13.md`).

## Files

- `server.py`: a made-up help desk and shop back office as an MCP server over stdio. 240 customers, 1084 orders, 368 tickets and 60 products from a fixed seed; 14 tools, four of which change something; lists come in pages of 25. Changes are appended to the file named by `DESK_STATE` and every call to the file named by `DESK_LOG`.
- `desk.json`: a tools file that names the server (`ahsare tools desk.json`, `ahsare run --tools desk.json script.ahs`, from this directory).
- `desk_cli.py`: one direct tool call from a shell, for the direct way.
- `desk.py`: the tools as Python functions, for the Python way.
- `tasks.py`: the four tasks and their answers, computed from the server's own data.
- `prep.py`: makes a workspace and a brief per task, way and run. `score.py`: checks each session's answer and the changes it made, and joins the usage numbers.
- `usage-1.json`, `usage-2.json`, `usage-3.json`: tokens, steps and milliseconds of the sessions as the agent harness reported them. `results-1.json` and so on: the scores.

## Results (Dec 19 2026, one model, 22 sessions, all correct)

An empty session of the harness is 141,846 tokens; "above empty" subtracts that. D is direct, P Python, A Ahsare.

| Session | Agent steps | Seconds | Tokens | Above empty | Tool calls at the server |
| :--- | ---: | ---: | ---: | ---: | ---: |
| quarter D | 205 | 178.3 | 215,068 | 73,222 | 203 |
| quarter P | 4 | 21.3 | 149,738 | 7,892 | 227 |
| quarter A | 6 | 21.9 | 149,655 | 7,809 | 227 |
| kitchen D | 54 | 54.5 | 167,005 | 25,159 | 52 |
| kitchen P (2) | 4, 4 | 20.1, 19.0 | 148,296, 148,169 | 6,450, 6,323 | 56, 57 |
| kitchen A (2, then 1 after the fixes) | 7, 6, 6 | 23.3, 21.6, 20.1 | 149,966, 150,172, 149,507 | 8,120, 8,326, 7,661 | 74, 54, 56 |
| top D | 29 | 39.9 | 158,609 | 16,763 | 27 |
| top P (2) | 4, 5 | 17.9, 17.2 | 147,925, 147,986 | 6,079, 6,140 | 50, 37 |
| top A (2, then 1) | 7, 8, 7 | 20.4, 25.5, 24.4 | 149,652, 150,105, 149,834 | 7,806, 8,259, 7,988 | 38, 39, 37 |
| close D | 11 | 22.3 | 157,004 | 15,158 | 9 |
| close P (2) | 4, 5 | 19.4, 22.1 | 148,551, 150,860 | 6,705, 9,014 | 21, 43 |
| close A (2, then 1) | 9, 6, 8 | 32.6, 27.1, 34.1 | 150,461, 149,562, 150,394 | 8,615, 7,716, 8,548 | 37, 56, 169 |

## With a delay per call (read-ahead, Dec 19 2026)

The sessions above ran against a server that answers at once, so a script's time was the model's time. A server in front of a web API takes time per call. `DESK_DELAY_MS=100` makes every call of `server.py` take 100 ms and answers calls side by side. `scripts/` holds the scripts the sessions wrote (ten Ahsare, seven Python), unchanged; `python3 bench/toolscripts/time_delay.py target/release/ahsare 100 out.json` runs them: the Ahsare scripts one call at a time and with read-ahead (`docs/DESIGN_V16.md`), where a loop's reads are asked for up to eight at a time without a word in the script (and a read that follows from another read's answer is sent as soon as that answer is in). Median of three runs, seconds (calls the server got); `time-100ms.json` has every row.

| Task | Python scripts | Ahsare, one call at a time | Ahsare, read-ahead |
| :--- | :--- | :--- | :--- |
| quarter | 22.82 (225) | 20.54 (203) | 3.40 (206) |
| kitchen | 5.71 (56), 5.61 (55) | 5.29 (52), 5.30 (52), 5.29 (52) | 1.15 (53), 1.15 (53), 1.05 (53) |
| top | 4.01 (39), 2.78 (27) | 2.87 (28), 1.04 (10), 1.04 (10) | 0.54 (28), 0.44 (13), 0.44 (13) |
| close | 1.77 (17), 0.56 (5) | 1.45 (14), 2.56 (25), 5.49 (54) | 0.84 (16), 0.64 (26), 1.45 (56) |

Every Ahsare script prints the same both ways. The Python scripts make their calls one at a time; a model could write threads or `asyncio`, and none of these did. With no delay there is nothing to gain, and a server that answers one call at a time gains nothing.

## A second run (tapes, Dec 19 2026)

A script is rarely run once. `python3 bench/toolscripts/time_tape.py target/release/ahsare 100 out.json` runs each Ahsare script in `scripts/` with `--record`, then again from the tape with `--replay` and no server (`docs/DESIGN_V17.md`), and through the gateway twice: as it is, and with one more line. Same server and delay as above, median of three, seconds (calls the server got); `time-tape-100ms.json` has every row.

| Script | First run (`--record`) | Replay from the tape | Gateway, first run | Gateway, with one more line |
| :--- | ---: | ---: | ---: | ---: |
| quarter-A1 | 3.382 (206) | 0.008 (0) | 3.479 (206) | 0.017 (0) |
| kitchen-A1, A2, A3 | 1.148, 1.048, 1.052 (53) | 0.004, 0.005, 0.005 (0) | 1.048, 1.053, 1.050 (53) | 0.006, 0.007, 0.007 (0) |
| top-A1, A2, A3 | 0.547 (28), 0.442, 0.444 (13) | 0.004, 0.005, 0.005 (0) | 0.549, 0.443, 0.443 | 0.006, 0.005, 0.006 (0) |
| close-A1, A2, A3 | 0.846 (16), 0.642 (26), 1.454 (56) | 0.004, 0.004, 0.004 (0) | 0.849, 0.643, 1.351 | 0.006, 0.006, 0.007 (0) |

Every replay prints what its first run printed. A tape gives the answers that were recorded; it does not see what has changed on the server since.

## What the direct way stands for

The sessions had a shell, not an MCP client, so a direct tool call was one `desk` command, and the brief forbade scripts, loops and pipes. The tool list in that brief is the JSON an MCP client puts in a model's context. Several calls could be sent in one step, as clients allow. The token figure is the session's total at its end; a client charges for the held context again on every step, which this figure does not show.

## Running it again

```bash
cargo build --release -p ahsare-cli
python3 bench/toolscripts/prep.py target/release/ahsare 2          # /tmp/ts: workspaces and briefs
# give each brief in /tmp/ts/briefs to a fresh agent session, note its tokens, steps and time in a usage file
python3 bench/toolscripts/score.py usage.json
```
