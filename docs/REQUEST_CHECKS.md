# Checking a request from words through undo

[Command guide](REQUESTS.md) · [Reproduction](../bench/edit/README.md#bilingual-requests) · [Previous maintenance failures](INTENT_CHECKS.md)

## Coverage of the 24 goals

| # | Goal | Implemented scope and check |
| ---: | --- | --- |
| 1 | Business vocabulary | Per-project terms keyed by ID. Conflicting phrases are refused. |
| 2 | Find behavior | Evaluate a named input on compatible isolated rules, e.g. `n=81=>false`. |
| 3 | Rank candidates | At most three IDs with reasons. The exact target ranked first on all 120 clear template requests. |
| 4 | Distinguish similar rules | Four related rules per project with overlapping names. Tied interpretations require clarification. |
| 5 | Turkish and English | Sixty clear cases and fifteen ambiguous cases in each language. |
| 6 | Identify ambiguity | Thirty clarifications without a proposal or a source write. |
| 7 | Compile intent | Typed field, operation, limit, unit and guard produce a strict native goal. |
| 8 | Relative edits | Set, add and subtract use the actual cutoff. A stated old value must agree with the source. |
| 9 | Boundary semantics | 280 cases cover open and closed bounds, direction and signed integer edges. |
| 10 | Units | Exact rational conversion for time, data and TRY subunits. Refuse implicit rounding and unknown conversions. |
| 11 | Conditional scope | A guarded decision needs an explicit guard. Both Boolean inputs are tested in replay. |
| 12 | Arithmetic | Eleven additional cases include percentages, decimals, incompatible units and overflow. |
| 13 | Simulate | Two isolated evaluators run 894 input pairs on original and proposed rules before writing. |
| 14 | Counterexample | A 301 answer for the inclusive shipping minimum of 300 differs on 300. |
| 15 | Independent verification | Compare interpreter observations with the independently specified cutoffs and compare the entire edited source with the reference module. |
| 16 | Remember failed attempts | Re-reading a proposal retains its history. A duplicate answer fails with `E_REPEAT`. |
| 17 | Targeted retry | Return the missing target, a boundary witness or a format correction. Two distinct answers close the trial. |
| 18 | Preserve other behavior | Strict native checks and exclusions, exact source checks and 120 byte-for-byte restorations. |
| 19 | Adaptive context | Drop whole optional fields under a reply cap while retaining scope and revision. |
| 20 | Choose a method | Historical prompt and reply costs per match affect the next brief. The fixture switched from short to explicit scope. |
| 21 | Session handoff | Relay in another process, reject stale source and term changes. |
| 22 | Frozen test set | 150 synthetic requests across six small projects. See limitations below. |
| 23 | Two model families | Paired prompts with Qwen2.5-Coder and SmolLM2. |
| 24 | Economic report | `agent economy` counts local brief exchanges. The offline report includes model failures and retries. |

[CLI integration tests](../crates/ahsare-cli/tests/agent_rules/intent.rs), [boundary oracle](../bench/edit/request_edges.py), [source replay](../bench/edit/request_replay.py) and [brief accounting](../bench/edit/request_cost.py) cover different layers. Linux Dev runs the boundary and source checks in [project_limits.rs](../crates/ahsare-cli/tests/project_limits.rs). The template suite is a regression test. Its reference answers never go to the model. The implementation was written with knowledge of the sentence families and project vocabulary.

## How far does the grammar transfer?

The separate [shipping wording check](../bench/edit/request_transfer.py) uses twelve phrasings of the same change. The adapter resolved six and asked for clarification on six, with zero wrong proposals. The phrases were written after implementation. Terms like “premium shoppers” and spelled-out numbers are examples of unsupported wording. The measured template success does not imply reliable interpretation of arbitrary prose.

## Tool traffic

For the shipping example with an explicit old and new price, the full response, the response capped at 96 tokens and a subsequent handoff took 116, 83 and 51 tokens with cl100k_base and 118, 83 and 51 with o200k_base. Counts include the newline. Two synthetic brief and answer pairs cost 15 tokens combined in each vocabulary. Only the second matched the proposed plan. The brief ledger excludes protocol and transport costs.

## Model experiment

[Freeze](https://github.com/ocop0909/ahsare/commit/d46efe4) · [Tasks](../bench/edit/requests150.py) · [Driver](../bench/edit/request_trial.py) · [Scorer](../bench/edit/request_report.py)

Each model received the same 150 requests twice. The baseline uses the original CLI at `82191c3` to obtain four current rules. Each line contains its name, comparison, unit and phrase in the task language. The assisted host uses the adapter at `4c322d5` to turn the same request into a proposed answer or `ask`. The host sends only that hint and the original request in the same prompt format. Both arms constrain replies to one of the four existing names and a numeric limit, or `ask`. The model can ignore the suggestion. A failed answer gets one generic failure message. The counterexample retry command is tested separately.

The assisted prompt includes the compiler's **complete proposed answer**. This measures a host doing structured work before calling the model. It does not show that the model learned the rule or independently calculated the change. When the request is supported, the host can use the checked preview directly and skip this model call. The model tests only score text. Reference changes are applied in isolated fixtures by a separate check.

Counts include prompt and generation usage on every recorded attempt. They exclude vocabulary setup, local tool traffic, grammar transport and external billing. Cost per correct clear task divides all clear-task tokens, including failures, by the number correct after at most one retry. A zero denominator is undefined. Clarifications are scored separately.

### Measured results

| Model and input | Clear correct / 120 | Clear input + output | Clear tokens per correct | Asked / 30 | Ambiguous input + output | Total tokens | Calls |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Qwen2.5-Coder 0.5B, rule list | 7 | 24588 + 2279 | 3838.14 | 0 | 6206 + 536 | 33609 | 293 |
| Qwen2.5-Coder 0.5B, suggestion | 109 | 6297 + 943 | 66.42 | 24 | 1567 + 144 | 8951 | 167 |
| SmolLM2 135M, rule list | 0 | 31073 + 3506 | undefined | 0 | 7560 + 878 | 43017 | 300 |
| SmolLM2 135M, suggestion | 98 | 8475 + 1331 | 100.06 | 13 | 2711 + 523 | 13040 | 189 |

Across all 150 tasks model token totals fell by 73.4% for Qwen and 69.7% for SmolLM. On just the 120 clear tasks the corresponding reductions were 73.1% and 71.6%. Neither total includes all project setup costs. SmolLM's initial success count is zero so there is no percentage saving per successful task for that comparison.

| Clear tasks | Baseline TR / 60 | Assisted TR / 60 | Baseline EN / 60 | Assisted EN / 60 | Gained | Lost | Both correct | Both wrong |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Qwen | 2 | 52 | 5 | 57 | 102 | 0 | 7 | 11 |
| SmolLM | 0 | 42 | 0 | 56 | 98 | 0 | 0 | 22 |

The observed gains in clear-task accuracy are 85.0 and 81.7 percentage points. Resampling paired projects with replacement 5000 times gives descriptive 95% percentile intervals of 77.5–91.7 and 71.7–88.3 points respectively. Only six related synthetic projects contribute to these intervals. They cannot establish a gain on new language families, real maintenance repositories or open-ended tasks.

Both runs together account for 949 model responses. No second attempt rescued a first failure in either arm. Even with the correct suggestion, Qwen changed the number in eleven final clear-task replies. SmolLM missed the target four times and missed the value nineteen times, with some overlap. On ambiguous requests Qwen ignored six clarification hints and SmolLM ignored seventeen. The host should surface clarification requests directly and require a checked proposal before any application.

### Follow-up

Use independent authors and unseen projects to test broader wording, including natural Turkish inflections, compound instructions and spelled-out numbers. Measure complete cold sessions, handoff and retries. Compare a host that skips inference on verified operations with a host that forwards the proposal. Treat a mismatched model echo as a disagreement requiring review.
