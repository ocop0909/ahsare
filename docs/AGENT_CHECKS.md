# Agent work in alpha.14

[Commands and limits](AGENT.md) · [Return proof scope](CHANGE.md)

The Rust checks below are in [decisions.rs](../crates/ahsare-cli/tests/agent_rules/decisions.rs). The tokenizer fixture uses [agent_context.py](../bench/edit/agent_context.py). The model experiment uses [agent_trial.py](../bench/edit/agent_trial.py).

| # | Feature delivered | Reproduction |
| ---: | --- | --- |
| 1 | Regenerate a project DNA map including signatures, dependencies and root rules | `dna_exposes_interfaces_and_edges_without_bodies` |
| 2 | Persist decisions by project and stable function ID | `agent_session_delta_and_reference_invalidation` |
| 3 | Pass a named handoff between CLI processes | `agent_session_delta_and_reference_invalidation` |
| 4 | Flag a repeated, previously recorded failed preview | `agent_checked_repair_and_grammar` |
| 5 | Report changed modules, markers, rules and new notes since handoff | `agent_session_delta_and_reference_invalidation`, tokenizer fixture |
| 6 | Enforce actual BPE reply budgets with cl100k_base and o200k_base | tokenizer fixture |
| 7 | Rank by task terms, include mandatory rules from caller paths and omit optional records | `metered_queries_are_read_only_and_include_inherited_rules`, tokenizer fixture |
| 8 | Supply typed interfaces, declared capabilities and available contracts without bodies | `dna_exposes_interfaces_and_edges_without_bodies` |
| 9 | Reuse a known response by reference and invalidate on changes | `agent_session_delta_and_reference_invalidation`, tokenizer fixture |
| 10 | Aggregate tool requests, responses and failures by operation and vocabulary | tokenizer fixture, `agent_checked_repair_and_grammar` |
| 11 | Change integer decision values in verified regions | `scalar_regions_match_interpreter_and_restore` |
| 12 | Change categorical text labels with type and alphabet checks | `scalar_regions_match_interpreter_and_restore`, `scalar_overlaps_unsupported_terms_and_bad_types_fail_closed` |
| 13 | Apply up to eight disjoint regions to one target | `disjoint_goals_are_proved_together` |
| 14 | Find a witness separating two valid interpretations | `agent_checked_repair_and_grammar` |
| 15 | Shorten supported Boolean decisions only after an equivalence check | `simplify_requires_a_shorter_equivalent_return` |
| 16 | Emit a short error with a target and failing input or expected type | `short_diagnostic_keeps_id_and_counterexample_or_expected_type` |
| 17 | Propose rechecked boundary repairs without applying them | `agent_checked_repair_and_grammar` |
| 18 | Emit JSON Schema enums and GBNF for validated proposals, including revision-bound short keys | `agent_checked_repair_and_grammar`, `short_keys_bind_the_reviewed_menu_to_current_sources` |
| 19 | Combine independent agent batches and detect overlaps before writing | `agent_merge_detects_conflicting_intentions_without_writing` |
| 20 | Measure model inputs, outputs, first answers and retries on 30 synthetic choices | model experiment below |

## Tokenizer fixture

The setup uses a temporary shop, a rule on a caller, a root target and 24 further callers. A full query and a 165-token query show the tradeoff between complete context and optional records. A known reference is useful only if the caller kept the preceding response. The fixture checks the final newline and independently reconstructs the cost ledger, including three failures out of 12 calls. It checks project isolation and budget rollback as well.

| Vocabulary | Full interface query | 165-token cap | Known reference | Ledger requests | Ledger replies |
| --- | ---: | ---: | ---: | ---: | ---: |
| cl100k_base | 665 | 158 | 9 | 232 | 1138 |
| o200k_base | 641 | 157 | 12 | 224 | 1130 |

The budgeted query omits some caller signatures. This is a measurement of selected context, with less detail than the full query. Both retain the mandatory caller rule. Reproduce with [the bench instructions](../bench/edit/README.md#local-decision-trial).

## Model experiment

The trial uses a local Qwen2.5-Coder-0.5B-Instruct Q4_K_M model, llama.cpp build 6500, greedy decoding, seed 117 and a 48-token generation cap. Each request selects from four verified alternatives. Ten tasks adjust shipping eligibility, ten change fees and ten choose labels. The six label values and numeric cutoffs vary. Option order is shuffled deterministically. Each pair gets the same prompt and options in alternating arm order. The second arm also receives a generated GBNF grammar. A wrong or unlisted answer gets at most one retry with a brief hint. Every attempt contributes its full prompt and generated token counts, including failed attempts. Exact answer matching after whitespace trimming is the success test. The harness never runs model-generated source.

An exploratory follow-up uses the same tasks and order of choices with a compact prompt and a one-letter grammar. Each selected key is resolved through the CLI and rechecked. This changes both the request format and the reply format, so comparison with the first two arms cannot isolate a grammar effect. A further exploratory variant keeps the target fixed and asks for the literal region specification using `--regions`. The two follow-ups use the same tasks after seeing initial results. Treat them as exploratory, with no independent holdout. Server-reported counts exclude the separate grammar parameter, client preprocessing, choice generation, CPU work and transport. These are narrow synthetic selection tasks. They do not measure autonomous software development or cross-language performance.

| Format | Correct first | Correct after retry | Unlisted replies | Calls | Input | Output | Total tokens |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Full command, free decoding | 27/30 | 27/30 | 2 | 33 | 4185 | 596 | 4781 |
| Full command, grammar | 27/30 | 27/30 | 0 | 33 | 4186 | 599 | 4785 |
| Letter choices, grammar | 7/30 | 11/30 | 0 | 53 | 6201 | 106 | 6307 |
| Region only, grammar | 28/30 | 28/30 | 0 | 32 | 3455 | 423 | 3878 |

The paired comparison eliminated two unlisted replies but gave no token savings or improvement in correct choices. Both arms failed the same fee task and two label tasks. For example, the expected fee was 6 and both selected 7 on the first attempt and retry. A valid expression can encode a wrong business decision.

The one-letter follow-up used the fewest output tokens. After all 23 retries it had the highest total cost and lowest accuracy. The region-only follow-up used 18.9% fewer model tokens than free full-command decoding on this set and solved one additional task. Check this finding on held-out tasks and other models before drawing a general conclusion. The [earlier paired agent trials](AGENT_EDITING.md) measure a different workload.

The paired trial used the GitHub build at `f546801`. Follow-ups used the Python adapter from this change with the prebuilt verifier at `6097699`. The [replay check](../bench/edit/agent_replay.py) validates 120 task/format records against the integrated CLI. The model weights, raw replies and session databases stay outside the repository.
