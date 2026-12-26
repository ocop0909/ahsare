# Can Ahsare help fix real bugs?

[English](README.md) · [Türkçe](README_TR.md) · [Protocol](PROTOCOL.md) · [Metrics](results/summary.json)

Ahsare used a public snapshot of [SWE-bench Verified](https://huggingface.co/datasets/princeton-nlp/SWE-bench_Verified/tree/c104f840cc67f8b6eec6f759ebc8b2693d585d4a). This is a custom test of **known-file Python edits**. It does not measure autonomous repository navigation or qualify as an official SWE-bench score. The reports are in English. A model may have seen these public bugs in training.

## Finding the line

On the first 71 patches with one deletion and one addition across nine projects, each tool searched by issue title with a 4,000-byte limit. The released preview returned 44,129 o200k_base tokens and showed the relevant line 36 times. Our passage BM25 baseline used 63,268 tokens and showed it 40 times. Excluding four cases with repeated lines gives **33 vs 38 out of 67**. Shorter excerpts lost targets.

We then added a mode that reads the report on standard input. It ranks nearby lines using title words, rare identifiers, quoted lines and matching traceback locations. Paths inside the report are never opened. Use a known source file on the development branch.

```sh
ahsare look --bytes 4000 --issue src/cart.py < issue.txt
```

The default budget includes headers and complete lines. It is measured in bytes. Use UTF-8 input up to 64 KiB for the report and 4 MiB and 200,000 lines for the source. A missing match gives E_NO_MATCH. A budget too small for a matching line gives E_BUDGET.

We [froze the follow-up](https://github.com/ocop0909/ahsare/blob/3c4ec085f53607821c763cc501e17b6e3072fdfe/bench/field/PROTOCOL.md) before scoring. The other 209 single-file, single-hunk Python patches included 77 without a nonblank deletion and six without a unique deleted line. The 126 remaining tasks cover ten repositories, including 67 Django cases. The primary target is the first nonblank deleted line occurring exactly once after trimming. The other column counts all such lines. A match measures visibility inside an excerpt.

| Search at 4,000 bytes | First target / 126 | All targets / 372 | Excerpt tokens |
|---|---:|---:|---:|
| BM25, title | 79 | 203 | 112,254 |
| Ahsare, title | 63 | 173 | 87,244 |
| BM25, full report | 66 | 184 | 114,502 |
| Ahsare, full report | 82 | 220 | 115,199 |

Using full reports, both found 56 targets. Ahsare alone found 26 and BM25 alone found ten. The difference was **+16 targets** (paired 95% bootstrap interval +4 to +27) with **0.6% more tokens**. Against the stronger title BM25 control the difference was +3 (−9 to +15), with 2.6% more tokens. The result depends on the query strategy. The bootstrap resamples tasks, so shared projects may make the interval optimistic.

## Repairing the bug

We used every SymPy case in the first set. [Upstream checks](https://github.com/ocop0909/ahsare/actions/runs/51942250716) reproduced all 17 failures on their original commits. The reference fixes passed all 17 regressions. Three sampled existing tests per task passed before and after each fix. Each proposed fix had to pass those same four checks in a fresh container with networking disabled. The suite uses selected pytest nodes with conftest loading disabled. A pass covers only those checks.

Both arms got the full report, the file path, one excerpt and the same two-line replacement grammar. No reference answer, chosen line number or test patch was supplied by the harness. A failed attempt got one retry with its previous answer and a generic error. The baseline uses a direct replacement. Ahsare edit must produce identical bytes to the specified change. The [first run](https://github.com/ocop0909/ahsare/actions/runs/51942471410) retrieved by title. The [exploratory run](https://github.com/ocop0909/ahsare/actions/runs/51943176148) used full reports for both searches on the same IDs. Keep these results separate.

[Per-task results](CASES.md) include all attempts and their costs. In the last run we reused the full-report Ahsare views. The [grammar constraint](https://github.com/ocop0909/ahsare/actions/runs/51943858695) allowed the model to select only visible old lines unique in the source. It still had to write the replacement.

| Search | Method | First try / 17 | Final / 17 | Candidates reaching tests | Input | Output | Total tokens |
|---|---|---:|---:|---:|---:|---:|---:|
| Title | BM25 | 0 | 0 | 0 | 49013 | 1226 | 50239 |
| Title | Ahsare | 0 | 0 | 0 | 34864 | 1555 | 36419 |
| Full report | BM25 | 0 | 0 | 0 | 50640 | 1118 | 51758 |
| Full report | Ahsare | 0 | 0 | 0 | 50920 | 1385 | 52305 |
| Full report | Ahsare + GBNF | 0 | 0 | 23 | 51339 | 2357 | 53696 |

These are Qwen2.5-Coder-3B-Instruct Q4_K_M inference tokens, including failures and retries. Do not add them to the o200k_base excerpt counts. In the first run, 51 of 68 attempts failed to identify a unique old line and the other 17 were invalid. The grammar cut match errors from 26 to zero in 34 attempts. Two replies were invalid and nine failed the edit check. Of the 23 attempts reaching tests, none passed all four checks. Cost per successful fix is undefined. The next experiment needs actionable test feedback and fresh projects.

## Sending a known fix

In a separate experiment the correct change was **given**. We applied the real reference patch, supplied the original and desired content, compared the result byte for byte and verified undo against the original. The [first run](https://github.com/ocop0909/ahsare/actions/runs/51943604051) stopped at a Django change that moved a line. We kept it and encoded the entire three-line span in both formats. The other 70 patches changed a single position.

| Encoding | Exact / 71 | Restored after edit | Payload tokens |
|---|---:|---:|---:|
| Git unified diff with zero context | 71 | unmeasured | 4,308 |
| [Ahsare, no context](https://github.com/ocop0909/ahsare/actions/runs/51943920668) | 68 | 68/68 | 2,865 |
| [Ahsare, shortest unique preceding context](https://github.com/ocop0909/ahsare/actions/runs/51944826258) | 71 | 71/71 | 2,945 |

Three ambiguous files stayed unchanged on the first complete run. The follow-up added 80 tokens across four files. We developed that rule after observing failures. On this set the resulting payload was **31.6% shorter** than the verified zero-context diff. Both formats include paths. Git used `git apply --unidiff-zero` with no index hashes. The count uses o200k_base and excludes source reads, preparing the answer, tool wrappers and verification. Sending the entire desired file to a model for this step would defeat the purpose. Use this when the approved result already exists locally.

The [native replay](https://github.com/ocop0909/ahsare/actions/runs/51945238115) checks every generated payload against the helper before applying and undoing it. Use [the preview guide](preview/README.md) to try it. This control does not measure autonomous repair.

## Reproduce the numbers

Run this from the repository root with Python 3.12. The summary requires only the standard library. It checks case IDs, source and view hashes, oracle checks, retries and token counts. A zero denominator makes cost per successful repair undefined. The 95% intervals use 10,000 paired draws with seed 117.

```sh
python3 bench/field/report.py > /tmp/field-summary.json
diff -u bench/field/results/summary.json /tmp/field-summary.json
```

[Case selection](cases.py) fixes the dataset revision and SHA-256. [GitHub repeated the search](https://github.com/ocop0909/ahsare/actions/runs/51943451303) on a fresh runner. [The workflow](../../.github/workflows/field-retrieval.yml) compares every view against the published metrics. The control, retrieval, model and transport workflows use separate branches. To rerun them in a fork with Actions enabled, push the measured revision to `field/controls`, `field/retrieval`, `field/repair`, `field/issue-repair`, `field/constraint`, `field/replay`, `field/anchor` and `field/pack` respectively. Use fresh branches. The inference runs download a model and use five CPU runners each. CPU differences can change generations even at temperature zero.

For each model run download artifacts field-0 through field-4 into matching folders. In Bash run `python3 bench/field/collect.py field-{0..4}/paired.jsonl`. Store the three outputs as paired.jsonl, full.jsonl and constrained.jsonl in a copy of the results folder. Save the replay and anchor artifacts as replay.jsonl and anchored.jsonl in that order. The pack run must reproduce anchored.jsonl. Replace the lookup and control rows with the corresponding artifacts and pass the folder to report.py. The snapshots contain outcome categories and hashes. They omit third-party source, reports and generated patches, so reviewing a candidate's semantics requires a rerun.
