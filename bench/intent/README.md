# What did the bilingual adapter change?

[Türkçe](README_TR.md) · [Try it](../../examples/ai/intent/README.md) · [Milestones](../../docs/AI_INTENT.md) · [Linux measurements](results/control.json) · [GitHub Actions](https://github.com/ocop0909/ahsare/actions/runs/51923888587)

## Preview quality

The [fixture](fixture.mjs) generates 240 synthetic requests, 120 per language. Each language has a development partition and three further project vocabularies with the same templates. Each partition contains 30 clear requests, 15 that need a group and 15 that must stop. Neither authors nor phrasing are independent. There is no human blind result yet.

| Development method | English correct / 30 | Turkish correct / 30 | Model calls per language | o200k tokens per correct proposal, EN / TR |
|---|---:|---:|---:|---:|
| Existing local command | 9 | 9 | 0 | unmeasured |
| Base rules | 24 | 24 | 0 | 193.6 / 206.0 |
| Mandatory review | 30 | 27 | 30 | 165.3 / 188.0 |
| Selective review | 30 | 27 | 6 | 167.3 / 190.2 |

The old command asked for clarification on 51 of 60 inputs in each language. The earlier threshold model requires one of four phrases. Even with a valid ID, field and value supplied, all 60 full sentences in each language stopped at `E_PHRASE`. The [baseline](baseline.mjs) uses the legacy parser only for that comparison.

Every new method asked on all 15 ambiguous cases and stopped on all 15 invalid cases per language, with no incorrect acceptances. The extra templates already identify an operation. Model review can reject that decision. The table cannot attribute the improvement to learning alone. Interface costs count one JSON request and reply per task including failures, excluding opaque references and revisions. The table divides all 60 exchanges by the correct clear proposals. It excludes approval, agent reasoning and model runtime. Selective review used fewer model calls than mandatory review and slightly more interface tokens.

On the additional vocabularies, selective review got 30/30 EN and 27/30 TR, asked on 15/15 and stopped on 15/15 per language. Three clear Turkish requests stopped at `E_UNCERTAIN` for `T limitini N artır` in museum-68, harbor-88 and station-108. No edits were applied by this evaluation. Top-one and top-three recall were both 60/60 in each language across the two partitions. This is a small two-rule ranking task.

## What the classifiers learned

[Training](../../lib/ai/intent_model.ahs) uses 111 labelled templates. Numbers are marked before classification and names are masked for role prediction. This tests slots after parsing. The numbers below count correct action, target, condition and numeric roles, in that order. The eight development templates per language and twelve extra templates per language are disjoint from training.

| Set | Seed 123 | Seed 456 | Seed 789 |
|---|---|---|---|
| Development EN | 8/8, 8/8, 1/1, 8/8 | 8/8, 8/8, 1/1, 8/8 | 8/8, 8/8, 1/1, 8/8 |
| Development TR | 8/8, 8/8, 1/1, 8/8 | 7/8, 8/8, 1/1, 8/8 | 8/8, 8/8, 1/1, 8/8 |
| Extra EN | 12/12, 10/12, 5/5, 13/13 | 12/12, 10/12, 5/5, 13/13 | 12/12, 10/12, 5/5, 13/13 |
| Extra TR | 10/12, 12/12, 4/4, 12/12 | 10/12, 12/12, 4/4, 12/12 | 10/12, 12/12, 4/4, 12/12 |

Of 0.50, 0.65, 0.80 and 0.90, 0.65 was the lowest threshold with no wrong development predictions accepted across all seeds. The default is seed 789. The adapter also checks agreement with the grammar. No invented target or number appeared in 50 copying cases per language.

## Other checks

- Across 20 process handoffs, the full summaries cost 6,865 o200k tokens and updates cost 4,425. The client reconstructed the same facts every time without requesting source. The local verifier still reads project files. Absolute checkout paths affect reference costs.
- For 20 controlled errors, concise responses used 375 instead of 573 tokens in English and 446 instead of 644 in Turkish. A client given the correction succeeded 20/20 times with either format per language. Real first-repair success and the most frequent errors remain unknown.
- For 16 possible cutoffs, a balanced question took 4 turns on average versus 8.4375 for the first distinguishing point. All 25 equality probes and 20 injected comparison faults were detected.
- Twenty real writes to disposable copies passed 240 guarded and unguarded checks. Two inconsistent edits to coupled rules left both files intact. Joint edits passed the native verifier. All 20 forbidden cases stopped and 20 valid proposals passed.
- The [integration tests](../../scripts/intent/check_project.mjs) caught 15 shared-caller conflicts. Fifteen independent pairs matched in both orders. Recovery covered interruptions after zero, one and two file replacements and protected an unexpected external edit. These are simulated process interruptions.

## Reproduce

Use the GitHub-built development CLI in `CLI`. Run from the repository root. The [workflow](../../.github/workflows/ai-portability.yml) compares normalized decisions and predictions. The model comparison has its own [workflow](../../.github/workflows/intent-pair.yml).

```bash
node bench/intent/baseline.mjs "$CLI"
node scripts/check_intent.mjs "$CLI" /tmp/intent-reports
node bench/intent/check_blind.mjs "$CLI"
```

## Independent evaluation

The [offline evaluator](blind.mjs) accepts a private directory outside the checkout. Use separate reviewers and pseudonymous IDs. Never commit private inputs. The synthetic self-test above exercises the protocol and split checks.

1. Prepare `projects/<project>/`, `model.json` and 240 rows in `requests.jsonl`. Each needs `id, lang, project, author, family, source, permission, allowed, origin, split, text`. Require `allowed=true` and `origin=human`. Use 60 dev and 60 test per language. No project, author, rule family or normalized sentence may cross that boundary.
2. Before training, an independent custodian fixes the split, expected distribution and reviewed key. Keep `gold.jsonl` separate and provide only its SHA-256 digest in `gold.sha256`. Each test ID needs `id, kind, reviewer, review, reason` with `review=resolved` and `kind=clear|ask|reject`. Resolve disagreements separately. Clear changes need a `changes` array with `id, guard, unit, from, to, preserve`. Use `preserve=otherwise`.
3. After training on development material only, run `node bench/intent/blind.mjs freeze "$CLI" "$PRIVATE"`. Repeat with `predict` in place of `freeze`. Record both printed digests independently. Only then deliver the key and run `score`. The evaluator retains losses and refuses to replace results. It scores unassisted previews. Human replies require a separate study.

Hashes help detect drift. They do not prove authorship, permission or reviewer independence. Each language must separately reach 24/30 correct, 15/15 questions, 15/15 refusals and zero incorrect acceptances.

## Two models and a direct edit

[GitHub run 51922650580](https://github.com/ocop0909/ahsare/actions/runs/51922650580) used revision `8a54551`, two pinned GGUF models and 30 [tasks](jobs.mjs) in both languages. These are six reusable patterns in one two-rule shop. Both formats show the same verified plan. The file format also includes the old file. A grammar fixes everything except the digits. Each incorrect response gets one retry. A matching output goes through the native approval and apply path in a disposable copy. The harness compares the file bytes. Model text is never executed.

| Model | Format | EN correct | TR correct | First try + retry successes | Input + output tokens | Failed attempts |
|---|---|---:|---:|---:|---:|---:|
| [Qwen2.5-Coder 0.5B](results/qwen.jsonl) | file | 0/30 | 0/30 | 0 + 0 | 29,302 + 6,360 | 120 |
| Qwen | goal | 23/30 | 26/30 | 42 + 7 | 12,567 + 940 | 29 |
| [SmolLM2 135M](results/smol.jsonl) | file | 0/30 | 0/30 | 0 + 0 | 33,634 + 6,960 | 120 |
| SmolLM2 | goal | 0/30 | 0/30 | 0 + 0 | 23,974 + 1,911 | 120 |

Qwen's goal cost 275.7 model tokens per correct edit. All other rates are undefined. The change in **total model tokens** for goal minus file was −22,155 for Qwen (paired 95% interval −23,635 to −20,608) and −14,709 for SmolLM2 (−14,721 to −14,700). We resampled 30 task IDs 5,000 times with both languages and both formats together. Tokenizers differ by model. A lower total with zero correct edits provides no evidence of efficiency per correct change. There is no percentage estimate or interval for that rate. Goal 175 stays open.

Two separate diagnostic reruns of Qwen on task 0 EN and 1 TR copied the unchanged 500 and 80 instead of 230 and 92 on both attempts. They are excluded from the measurement. The experiment measures delivery after the answer has already been found. It does not evaluate discovery, novel programs or total autonomous agent cost.

The [direct control](direct.mjs) used the same requests, simulated local approval and no model. All 30 edits in each language matched the expected file and all 60 translated repeats were blocked. No private inputs were used. This is the preferred path for these supported commands.

```bash
node bench/intent/direct.mjs "$CLI"
node bench/edit/intent_report.mjs bench/intent/results/qwen.jsonl bench/intent/results/smol.jsonl
```

[Cross-platform replay at 6f1571e](https://github.com/ocop0909/ahsare/actions/runs/51923409336) passed Linux, Windows, macOS and the shared comparison after resolving a temporary path alias in the recovery test. [The next run at 4c8bc40](https://github.com/ocop0909/ahsare/actions/runs/51923888587) includes the checked alternative and offline evaluation tests. These runs exclude the two external model measurements. The release remains on hold.
