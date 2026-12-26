# Repairing Python from a failing test

[English](README.md) · [Türkçe](README_TR.md) · [All 30 records](CASES.md) · [Protocol](PROTOCOL.md) · [Counters](results/summary.json)

The solver receives the **old repository and an upstream regression test module**. It has to identify the production file, line and replacement. A test can reveal names and expected behavior. We did not measure understanding a free-form issue or writing the reproducer. This is a custom historical experiment with public code that a model could have seen in training.

## What worked after we changed the rules

- In [NetworkX](https://github.com/networkx/networkx/commit/fbd96ecfb58b39d0265c6011504a00f1534eb727) a new exception rule recovered the exact upstream file. The default suite passed 5,406 tests and skipped 55.
- In [Packaging](https://github.com/pypa/packaging/commit/258202ed7f796bdb8a65252a66c3fbd3e69e97f6) the solver changed how a name is matched. Upstream changed the pattern. All 27,096 tests passed. An additional [comparison](results/witness.jsonl) checked 354,312 calls. Values and exceptions matched on every call. We enumerated strings of length zero through five over eleven characters, testing both validation modes. This finite set includes whitespace, line breaks and Unicode. It leaves longer inputs and other characters open.

Both searches ran without a language model. We had seen failed tests before adding these rules. [Replaying both selected tasks](https://github.com/ocop0909/ahsare/actions/runs/51953921844) checks reproducibility, with the old archive and updated test file downloaded separately. The same solver runs for both. The scoring job sees the reference hashes only after both searches finish.

## What failed

Our [first rules](../../examples/ai/repair.ahs) picked a change in [a NetworkX graph calculation](https://github.com/networkx/networkx/pull/7804) that passed 5,532 tests. It changed subtraction to addition. The real fix replaced exponentiation with multiplication. On five complete bipartite graphs with equal part sizes from four to eight, the accepted edit returned true and upstream returned false every time. We rejected the result. A later exact match after seeing this fix is marked K.

[More Itertools](https://github.com/more-itertools/more-itertools/commit/7de169f) passed 679 tests with one skip in the follow-up. Two of six additional inputs disagreed with upstream. A truthy, non-callable reversal attribute distinguished the behaviors. We counted this as a disagreement. The [witness program](witness.py) evaluates the old, selected and reference versions. The [grader](compare.py) reconstructs the already selected files and checks their hashes first. Neither file generates search candidates.

## Initial comparison

The first 21 records comprised ten from NetworkX, eight from Packaging and three from More Itertools. One was configuration only. Seven test modules passed on old code. Three more had failing controls even on the reference. The latter three retained all costs. On ten usable tasks the correct file came first seven times and appeared somewhere in the ranked trace ten times. Eight traces included the changed line. Six ranked it in the first ten rows.

| Method | Proposals | Tested | Model tokens | Exact qualified fixes |
|---|---:|---:|---:|---:|
| Qwen2.5-Coder-3B | 26 | 0 | 28,648 | 0 |
| Ahsare rules | 286 | 263 | 0 | 0 |
| Rules then replay model fallback | 308 | 263 | 23,453 | 0 |

All model replies failed the one-line validity gate. This is a weak baseline. The fallback totals replay recorded model calls only when local search did not select a patch. That policy would skip the model even for the faulty graph change. **No saving per correct repair is established.** The rules had up to 40 attempts versus two for Qwen. Test execution costs time and CPU. Token counts exclude infrastructure, benchmark development, and subsequent exploratory runs. The heuristics are implemented in Ahsare and Python. Python instruments pytest and extracts source spans, Ahsare ranks lines and generates edits, and the native CLI checks and applies the proposed bytes.

## Did the improvement transfer?

We froze the rules on nine new records from Click, attrs and Jinja. Four met the controls, two had failing reference suites, two did not reproduce a failure and one lacked a usable trace. The correct file came first on three of four eligible tasks. Only one changed line was in the top ten. **None of the four was repaired.** We retained 16,571 additional Qwen tokens for all six attempted tasks. The model again produced no valid replacement.

Across both sets the model used 45,219 tokens, including retries. The first-pass fallback simulation used 40,024. It would have accepted a known wrong change. The two positive follow-ups above do not establish an end-to-end benefit. The next comparison needs a model that can produce valid edits and new, independent test cases.

## Reproduction

Run these commands at the repository root with Python 3.12. The report reads only committed metrics. It validates manifests, attempts, matched outcomes and candidate hashes. The table links each upstream change.

```sh
python3 bench/blind/test_report.py
python3 bench/blind/report.py > /tmp/repair-summary.json
diff -u bench/blind/results/summary.json /tmp/repair-summary.json
python3 bench/blind/table.py
```

For the two model-free cases, push this revision to a fresh `blind/proof` branch in a fork with GitHub Actions enabled. [Workflow](../../.github/workflows/blind-proof.yml) · [Full experiment and original runs](RUNS.md). No model keys are needed. Do not apply a candidate to a live checkout. An independent behavioral check is still needed even after a suite pass.
