# Twenty agent workflow checks

[Command guide](INTENT.md) · [Earlier selection experiment](GOAL_CHECKS.md) · [Benchmark instructions](../bench/edit/README.md#five-language-maintenance)

The CLI scenarios are in [intent.rs](../crates/ahsare-cli/tests/agent_rules/intent.rs). The session fixture is [session.py](../bench/edit/session.py). All numbers below refer to specific fixtures.

| # | Scope | Check |
| ---: | --- | --- |
| 1 | Find a marked function by query, refuse tied matches | `isolated_points_have_a_distinguishing_input` |
| 2 | Generate distinct, verified interpretations of two integer bounds | Five candidates on an initially true build rule, mask and pick checks |
| 3 | Ask about an ambiguous pair without saving a change | The unbraced pair refuses `--save` |
| 4 | Exclude only the requested points | Check 2 through 8 after excluding 3 and 7 |
| 5 | Return a concrete counterexample | 4 distinguishes the two interpretations, a second comparison finds 0 |
| 6 | Transfer only the records that changed | Reconstruct the full view from a note patch and a source patch |
| 7 | Enforce a project-local cumulative tool budget | Independently sum the quoted requests and replies, including an error, and reject a note over budget |
| 8 | Count ordinary UTF-8 input in Rust | Two embedded vocabularies, Turkish, emoji, empty text and special-token spelling |
| 9 | Learn from judged selections | Record actual response length and reference match, reject trial reuse and switch methods |
| 10 | Retire unrelated records and expired failed attempts | Reconstruct a fresh target view after changing focus |
| 11 | Admit only the checked decision subset for isolated execution | Refuse a printing function and block an edit with a failed purity gate |
| 12 | Check affine integer operations over an explicit domain | Reject multiplication overflow and separate addition overflow |
| 13 | Shadow a dependent function at three supplied inputs | `pure_gate_and_isolated_shadow_ignore_top_level_code` |
| 14 | Expose changed callers and unverified returns in a risk score | One changed caller scores 25, a formula is explicitly unverified |
| 15 | Minimize a failing request by removing statements | Preserve the overflow diagnostic after deleting a separate goal |
| 16 | Complete independent drafts together | Combine an equality postcondition and examples, reject ambiguous inputs and stale revisions, undo both edits together |
| 17 | Reuse a saved library decision | Check all partition cells for equivalence after synthesis |
| 18 | Coalesce overlapping proposals or return a conflicting point | Equal outputs combine, unequal outputs disagree at 4 |
| 19 | Generate a current usage record | Check the actual threshold, signature and exclusions |
| 20 | Measure the same maintenance requests in five languages | [Fixed tasks](../bench/edit/maintenance.py) and [runtime checks](../bench/edit/maintenance_verify.py) |

## Session costs

A shipping decision has 14 callers. A project rule applies to one caller. A fresh client stores the first response. The next requests confirm that nothing changed, add a note, then change the threshold. The test reconstructs each resulting view and compares it with a fresh query. It also checks changed focus, failed calls, token ceilings and feedback selection. Each response count includes its final newline.

| Vocabulary | Initial | Unchanged | Note delta | Source delta | Task ledger |
| --- | ---: | ---: | ---: | ---: | ---: |
| cl100k_base | 537 | 25 | 57 | 75 | 836 |
| o200k_base | 519 | 22 | 54 | 76 | 797 |

The ledger sums the initial request and reply, confirmation, note and source refreshes and a stale-reference failure, including the CLI request strings. The ledger excludes independent control queries and the separate command that creates the note. For both vocabularies, a deliberately invalid answer switched the next selection from keys to regions. The following reference-matching response was counted as a pass. This tests the accounting mechanism, without estimating how much a real model benefits from adaptation.

## Maintenance experiment

The [frozen protocol](https://github.com/ocop0909/ahsare/commit/da73680) takes six admission limits from Ahsare's [project operations](../crates/ahsare-cli/src/project_memory/limits.rs). The Rust module is checked against the exact repository implementation, excluding its module comment. Four translations keep the same function names, order and comparisons. The task is to change one inclusive limit without touching the others. Each trial starts from the original module. Five request forms cover a direct new maximum, a first rejected value, inclusive wording and two arithmetic adjustments. Thirty tasks times five languages produce 150 independent requests per protocol.

The model receives the entire short module and task without an answer menu. Language order is shuffled for each task using seed 63101. The response is a typed edit of the form `function_name=integer`. The harness accepts an existing identifier and up to nine digits. It renders a candidate from the fixed template and compares that module to the reference edit. Unparseable or incorrect responses get at most one retry, with the failure category only. Every recorded attempt contributes its full prompt and generated token counts. Model output never goes to a shell, interpreter or compiler.

The separate [GitHub Linux check](../crates/ahsare-cli/tests/project_limits.rs) runs trusted templates for the original module and all 30 reference edits. For each version it checks all six functions on the union of the original and updated cutoffs and their direct neighbors. This yields 642 observations per language. The Python oracle requires an exact match for each Boolean result.

### Model conditions and failure analysis

Both runs use Qwen2.5-Coder-0.5B-Instruct Q4_K_M at revision `ebb2015119c907b064c512bf053e945850b5875f`, llama.cpp b6500, a single CPU thread and slot, context 2048, greedy decoding, seed 117 and a 48-token generation limit. Prompt caching is disabled. Generation stops on the first newline or end-of-turn marker. Server counts exclude transport, the separate grammar parameter and local verification.

The initial run was interrupted after 16 complete pairs of attempts. Resuming retained those rows. The server logged 300 completed responses across both processes, matching the 300 scored attempts. The interrupted in-flight request had no usage report. Of the 300 recorded replies, all failed the format check and 262 were the literal word `integer`. Even some answers with a correct number used `integer` as the function name. This is a failure of the protocol with this model. A comparison of first-run token totals cannot establish which language is more efficient for successful tasks.

The [exploratory follow-up](../bench/edit/maintenance_constrained.py) keeps the same model, prompts, task order, retry policy and scorer. It supplies GBNF for the six valid identifiers followed by an equals sign and one to nine decimal digits. The grammar supplies no task-specific choice of identifier or numerical hint. It prevents malformed replies but permits semantically incorrect edits. This follow-up reuses the same tasks after observing format failures. These are maintenance tasks on one small production module and four translations. They do not measure unrestricted code generation, retrieval in a large repository or provider charges.

| Language | Initial correct / 30 | Input + output | Total | With grammar correct / 30 | Calls | Input + output | Total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Ahsare | 0 | 10904 + 225 | 11129 | 5 | 55 | 10009 + 376 | 10385 |
| Go | 0 | 10371 + 126 | 10497 | 6 | 54 | 9385 + 378 | 9763 |
| Python | 0 | 10739 + 139 | 10878 | 6 | 54 | 9704 + 364 | 10068 |
| Rust | 0 | 11844 + 170 | 12014 | 7 | 53 | 10460 + 349 | 10809 |
| TypeScript | 0 | 10749 + 157 | 10906 | 7 | 53 | 9514 + 370 | 9884 |

Each initial condition used 60 calls. Counts include failed attempts and retries. All 269 constrained replies had a valid format. All 31 successes came on the first attempt. None of the 119 retries recovered a failure. Across languages, all successes were on requests stating the new maximum directly or using inclusive wording. No model response solved a first-rejected-value or arithmetic task.

Of Ahsare's 30 final constrained answers, five were correct, seven missed only the function name, four missed only the number and fourteen missed both. Ahsare scored lowest on these tasks. These results give no evidence of an overall token advantage.

### Separate compiler checks

The [GitHub runtime fixture](../bench/edit/maintenance_verify.py) checked 642 input cases per language, 3210 in total. The original module and trusted edits agreed with the expected results in all five languages. The [replay](../bench/edit/maintenance_replay.py) checks that each exact reference choice yields a verified plan, applies it, checks the entire source and restores the original with undo. No generated model output is executed.

After the model trial, the query “total team assignments” matched `team_batch` instead of `assignment_count`. This prompted a change to prefer longer whole words and to recognize a simple English plural. Replay now also supplies each reference noun phrase and the **known signed difference** to `intent adjust` and compares its entire plan to the exact choice. This diagnostic bypasses interpreting the original instruction and was designed after seeing the results. It cannot count toward model accuracy.
