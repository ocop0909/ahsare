# Paired editing trials

Each set gives Claude Code six requests to change third-party code. The baseline uses its own tools. The other arm also sees the [skill](../../skills/ahsare/SKILL.md) and has a prebuilt CLI on its search path. Both arms can use ordinary tools. Each attempt starts in its own directory. Checks are added only after the agent finishes.

## Reproduce the fresh set

Use an isolated test account with access to Claude Code. The requests consume model usage. Keep the prebuilt binary off the normal PATH so the baseline cannot invoke it by name. Run from this directory. The working directory and JSON can contain third-party source and diagnostics. Keep them outside version control.

```sh
work=$(mktemp -d)
npm install --prefix "$work" chai@6.3.0 magic-string@1.4.5 fdir@6.5.0 tinybench@6.2.5 @jridgewell/sourcemap-codec@1.6.0
NODE_LIBS="$work/node_modules" AHSARE_BENCH_WORK="$work/runs" python3 run.py fresh 3 "$work/results.json" /path/to/ahsare
/path/to/ahsare cost report "$work/results.json"
/path/to/ahsare cost report "$work/results.json" --json
```

The measured environment used Python 3.12.3, Node 24.22.3 and Claude Code 2.1.358. `fresh.py` tests assertion messages, replacement limits, directory traversal, nested directory comparison, cookie priorities and archive size limits. Other sets are `kit` (16 modules of Python's library), `libraries` (semver 7.8.6, picomatch 4.0.7, ws 8.23.1, source-map-js 1.2.4) and `mixed` (PostCSS 8.5.34 and eleven Python modules).

## Report format

`ahsare cost report FILE` reads a JSON array, or use `-` for stdin. Every row has a zero-based repeat, arm, task name and measurements. Example input for the smallest paired report follows.

```json
[
  [0, "plain", "example", {"read":100,"out":12,"cost":0.04,"turns":2,"ok":true}],
  [0, "ahsare", "example", {"read":70,"out":10,"cost":0.03,"turns":1,"ok":false}]
]
```

Each task must have both arms for every repeat. The older names `skill` and `ctx` are accepted for `ahsare` and `read`. Duplicate, missing and malformed rows stop the comparison. A row without usage is saved as null by the runner. An entire omitted task or final round cannot be inferred from the rows alone, so check the intended sample size. Reports are limited to 32 MiB.

`read` includes uncached input, cache creation and cache reads. Reported USD is the tool's estimate, not an invoice. USD per pass includes the spend of failed attempts. Undefined ratios are null in JSON. Turns count all model turns, including successful work. They do not measure retries separately.

Run `python3 bench/edit/identity.py /path/to/ahsare` from the repository root with Python’s `tiktoken` to check a 1,000-file [project handoff](../../docs/PROJECT_MEMORY.md). This script counts individual tool replies and makes no model calls.

Run `python3 bench/edit/preserve.py /path/to/ahsare` from the repository root with `tiktoken` to count [return policy](../../docs/PRESERVE.md) requests and responses including rejections.

Run `python3 bench/edit/callers.py /path/to/ahsare` with `tiktoken` to reproduce [caller policy and regression case measurements](../../docs/CALLER_CHECKS.md) in a temporary project.

[Results and limitations](../../docs/AGENT_EDITING.md) · [Standalone Ahsare function measurements](../../docs/FUNCTION_CONTEXT.md)

Run `python3 bench/edit/choices.py /path/to/ahsare` with `tiktoken` to measure [Boolean draft choices](../../docs/CHOICES.md), including the distinguishing input, example filters, schema and rejected requests.

Run `python3 bench/edit/infer.py /path/to/ahsare` with `tiktoken` to compare named examples and compact tables, count rejected requests, and check 50 [rule inference](../../docs/INFER.md) fixtures against independently constructed expected expressions.

For project exclusions and verified draft transfers, run these scripts with a GitHub-built CLI.

```sh
python3 bench/edit/never_matrix.py /path/to/ahsare
python3 bench/edit/never.py /path/to/ahsare
```

The matrix compares probes with Python Boolean and integer operators. The transfer fixture uses `tiktoken` to count complete command and reply strings. Both use temporary projects and keep policy files separate from the caller's repository. See [the workflow and its limits](../../docs/NEVER.md).

## Local decision trial

The [agent check record](../../docs/AGENT_CHECKS.md) describes the 30 synthetic tasks and results. Use Python 3.11+, a portable GitHub build of Ahsare, tiktoken for the context check and a local llama.cpp server. The measured server used build 6500, a single CPU thread and `Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF` at revision `ebb2015119c907b064c512bf053e945850b5875f`. The file was `qwen2.5-coder-0.5b-instruct-q4_k_m.gguf` with SHA-256 `1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32`.

```sh
llama-server -m /path/to/coder.gguf -ngl 0 -c 2048 -t 1 -tb 1 --threads-http 1 -np 1 --host 127.0.0.1 --port 19473
```

From the repository root in another terminal, with the binary path assigned to `A`, use a fresh directory for model replies.

```sh
work=$(mktemp -d)
python3 bench/edit/agent_context.py "$A"
python3 bench/edit/agent_trial.py "$A" "$work/paired.jsonl"
python3 bench/edit/agent_trial.py "$A" "$work/keys.jsonl" --keys
python3 bench/edit/agent_trial.py "$A" "$work/regions.jsonl" --regions
python3 bench/edit/agent_replay.py "$A" "$work/paired.jsonl" "$work/keys.jsonl" "$work/regions.jsonl"
```

The trial records raw model outputs under the selected work directory. Keep them out of source control. Replay revalidates the options and all answer classifications against the supplied CLI. It sums the original token measurements without calling the model again.

### Decision goals and held-out selection

Use a GitHub-built binary. These checks use temporary isolated projects. The cost fixture needs tiktoken with cl100k_base and o200k_base available.

```sh
python3 bench/edit/goal_matrix.py "$AHSARE"
python3 bench/edit/goals.py "$AHSARE"
```

[Held-out results and limitations](../../docs/GOAL_CHECKS.md) cover the script frozen at `eace1bf`. Start an isolated llama.cpp b6500 completion server with one of the specified Q4_K_M models, one CPU thread, no GPU layers, context 2048 and a single slot. Bind only to 127.0.0.1 on port 19473. Repeat with the second model and a different private log path. The inference script refuses to overwrite a log. The scorer requires the complete paired set. Replay checks candidate validity without a running model.

```sh
python3 bench/edit/heldout.py "$AHSARE" "$PRIVATE_LOG"
python3 bench/edit/heldout.py score "$SMALL_LOG" "$LARGE_LOG"
python3 bench/edit/heldout_replay.py "$AHSARE" "$SMALL_LOG" "$LARGE_LOG"
```

The score columns are file, arm, correct at first try, correct after retry, unlisted attempts, calls, prompt tokens, generated tokens and total. Keep raw completions and model files outside the source tree.

### Five-language maintenance

The [results and scope](../../docs/INTENT_CHECKS.md) distinguish the frozen baseline from the constrained follow-up. For both, use llama.cpp b6500 with Qwen2.5-Coder-0.5B-Instruct Q4_K_M on loopback port 19473, CPU only, one thread and one slot with context 2048. Use separate private output paths for the two arms. The scripts resume from complete rows in those files. Keep them outside version control.

```sh
python3 bench/edit/maintenance.py run "$BASE_LOG"
python3 bench/edit/maintenance_constrained.py "$MASK_LOG"
python3 bench/edit/maintenance_replay.py "$AHSARE" "$BASE_LOG" "$MASK_LOG"
python3 bench/edit/session.py "$AHSARE"
```

Use the prebuilt binary from GitHub Actions for replay. The model logs are scored as data. The separate replay and undo checks use independently generated reference edits. The session audit needs tiktoken with cl100k_base and o200k_base cached. The cross-language execution fixture in `maintenance_verify.py` runs only on GitHub Actions via [the Dev Linux test](../../crates/ahsare-cli/tests/project_limits.rs). It renders the initial version and 30 reference versions, runs all five language implementations and compares each at the same 642 points. The same job also checks 30 pairs of exact and relative edits against each other and restores the original module after every application. The relative edits receive the reference noun phrase and signed adjustment as inputs.

### Bilingual requests

Use the GitHub portable CLI from `82191c3` for BASE and `4c322d5` for ASSISTED. Use the latest development CLI for AHSARE. See [the report](../../docs/REQUEST_CHECKS.md) for what each arm measures. Keep weights and the four log files outside version control in a private directory. The trial resumes after the last complete row. Use a fresh directory for a new run.

Both arms use local llama.cpp b6500 with a single slot, CPU only, context 2048, greedy decoding, seed 117 and a limit of 48 generated tokens per call. Prefix caching is disabled in the request. Both use the ChatML envelope in the driver. Set PORT to the loopback server port. Use the following GGUF files from pinned repository revisions.

| Model | Repository | Revision | File | Threads |
| --- | --- | --- | --- | ---: |
| Qwen | Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF | ebb2015119c907b064c512bf053e945850b5875f | qwen2.5-coder-0.5b-instruct-q4_k_m.gguf | 2 |
| SmolLM | bartowski/SmolLM2-135M-Instruct-GGUF | 09816acd5d99df7be770d85ea30822623dab342c | SmolLM2-135M-Instruct-Q4_K_M.gguf | 1 |

Run this block for each model with a different LOG prefix.

```sh
python3 bench/edit/request_trial.py "$BASE" "$LOG-base.jsonl" base "$PORT"
python3 bench/edit/request_trial.py "$ASSISTED" "$LOG-assisted.jsonl" assisted "$PORT"
python3 bench/edit/request_report.py "$LOG-base.jsonl" "$LOG-assisted.jsonl"
```

The independent checks below require no local model. The last one needs tiktoken with cl100k_base and o200k_base available. Run with assertions enabled.

```sh
python3 bench/edit/request_edges.py
python3 bench/edit/request_replay.py "$AHSARE"
python3 bench/edit/request_transfer.py "$AHSARE"
python3 bench/edit/request_cost.py "$AHSARE"
```
