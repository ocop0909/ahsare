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
