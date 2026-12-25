# Local operations acceptance results

Baseline `ee9b930`. Every operation is local. No inference service, prompt, API key or fallback to a model is part of the execution path. The native commands must run with Python absent. The bilingual bridge may use an isolated Python standard library. The following 24 checks passed on the Linux development build. See the [command guide](LOCAL.md) for scope and limits.

| # | Task | Acceptance condition |
| ---: | --- | --- |
| 1 | Explain a marked threshold | Include the active guard, literal cutoff and accepted integer interval |
| 2 | Evaluate a list of inputs | Report the Boolean result for each supplied value in order |
| 3 | Count accepted and rejected integers | Count exactly even over the full signed 64-bit domain |
| 4 | Find the closest satisfying input | Return null when no solution exists |
| 5 | Generate boundary cases | Keep valid neighbors of both open and closed endpoints |
| 6 | Find overlap between two rules | Return the common interval or an empty result |
| 7 | Detect a coverage gap | Show the uncovered interval within specified bounds |
| 8 | Check implication | Provide a concrete counterexample when the implication fails |
| 9 | Scale a limit by a rational factor | Reject fractional results, zero denominators and overflow |
| 10 | Round upward to a multiple | Preserve an already aligned value |
| 11 | Round downward to a multiple | Reject a zero step |
| 12 | Clamp to a permitted range | Reject reversed bounds and skip an in-range cutoff |
| 13 | Tighten a threshold | Respect the direction of the comparison |
| 14 | Relax a threshold | Preserve the comparison and active scope |
| 15 | Align two rules | Translate an open bound into a closed bound when needed |
| 16 | Maintain a fixed offset from a reference | Derive the new accepted edge from the original snapshot |
| 17 | Swap two accepted boundaries | Apply both edits together and undo both together |
| 18 | Permit an interval | Change only previously rejected inputs |
| 19 | Exclude an interval | Change only previously accepted inputs |
| 20 | Change isolated points | Deduplicate inputs and preserve intervening values |
| 21 | Execute a batch | Reject duplicate writes, block the whole batch on a bad operation |
| 22 | Require an expected result | Check assertions against the final combined plan before writing |
| 23 | Route Turkish and English requests directly | Resolve known requests and return unresolved questions without model calls |
| 24 | Bind approvals to plans and recover | Reject stale previews, enforce exclusions and ownership, and verify exact undo |

## Evidence and reproduction

Use the repository root and the absolute path to the GitHub-built CLI. Python is the test driver. The [native query matrix](../bench/edit/local_matrix.py) removes Python from the CLI search path.

```sh
python3 -B bench/edit/local_matrix.py "$CLI"
python3 -B bench/edit/local_edits.py "$CLI"
python3 -B bench/edit/local_replay.py "$CLI"
```

- The matrix made 1,008 native calls across 144 ordered rule pairs. [CLI regression tests](../crates/ahsare-cli/tests/agent_rules/local.rs) cover signed limits, guard selection, stale inputs, cross-file batches, dependent rules and undo.
- The [edit checks](../bench/edit/local_edits.py) applied and reversed 44 changes, compared 660 interpreter results with an independent expectation and checked four unchanged cases.
- The [bilingual replay](../bench/edit/local_replay.py) applied 60 Turkish and 60 English requests, compared the source and restored it byte for byte. Another 30 cases requested clarification without writes. These are fixed tasks from the supported grammar.
- On Linux, prefixing each matrix and replay invocation with `strace -f -qq -e signal=none -e trace=%network -o trace.log` recorded zero network calls in both runs. These are observations for the fixtures. They do not measure token savings for an agent.
