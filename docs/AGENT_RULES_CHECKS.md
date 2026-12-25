# Agent rules and checked changes

The alpha.14 development branch includes the following workflows. These checks cover the restricted Boolean return verifier. They do not prove general program correctness. Each entry below points to a reproducible check. [Usage and policy semantics](NEVER.md) and [draft completion](FILL.md) describe the limits.

The short test names in the table refer to [agent_rules.rs](../crates/ahsare-cli/tests/agent_rules.rs). The additional language tests are in [never.rs](../crates/ahsare-lang/src/context/preserve/never.rs) and [band.rs](../crates/ahsare-lang/src/context/project/choices/band.rs).

| # | Delivered behavior | Acceptance check |
| ---: | --- | --- |
| 1 | Audit a root manifest after a function rename | `check_and_list_by_stable_id` |
| 2 | List rules for a selected ID with file line numbers | `check_and_list_by_stable_id` |
| 3 | Forbid an outcome over Boolean flags, exact integer points and open or closed intervals | `conflict_violation_and_redundancy_are_distinct`, `bounds_and_unsupported_sources_fail_closed` |
| 4 | Detect intersections of opposite rules before evaluating return values | `policy_overlap_detects_contradictions` |
| 5 | Identify a rule covered by other exclusions | `find_redundant_exclusions` |
| 6 | Produce witnesses for uncovered regions | `coverage_reports_witnesses_and_strict_gate` |
| 7 | Require coverage of all supported inputs for one ID | `coverage_reports_witnesses_and_strict_gate` |
| 8 | Explain the output at a named point, including matching lines | `explain_a_single_decision` |
| 9 | Derive and merge candidate exclusions without modifying policy | `learns_compact_exclusions_without_writing` |
| 10 | Export named examples, one per region | `boundary_table_transfers_to_a_new_function` |
| 11 | Export paired boundary observations as reusable input tables | `boundary_table_transfers_to_a_new_function` |
| 12 | Return machine-readable counts with an exact response budget | `json_and_exact_budget` |
| 13 | Reject symlinked rule files in CLI and MCP on Unix | `reject_symlinked_manifest` |
| 14 | Check the effect of a dependency edit on a protected caller two imports away | `transitive_rule_guards_a_dependency` |
| 15 | Bind a protected delta to policy and source content and reject stale applications | `preview_binds_manifest_and_rechecks_writes` |
| 16 | Prevent the short editor from changing the manifest | `policy_cannot_be_edited_by_short_edit` |
| 17 | Validate all proposed source edits together before writing any file | `multi_file_edit_is_checked_before_first_write` |
| 18 | Infer finite integer ranges, including one-point intervals | `both_edges_and_their_complement` |
| 19 | Infer the complement of an interval, including negative endpoints | `complement_transfers_between_modules` |
| 20 | Ask for the missing boundary instead of emitting a guessed cutoff | `range_inference_asks_then_fills` |
| 21 | Fill a draft from a uniquely selected existing helper | `fill_helpers_only_if_unique` |
| 22 | Write a checked inferred expression and restore exact source bytes on undo | `fill_checked_rule_preserves_bytes_and_undo` |
| 23 | Reject ambiguity, an outdated preview or a budget too small for the write receipt | `fill_requires_unambiguous_decision_and_current_revision` |
| 24 | Replay saved regression cases on proposed fills | `fill_fails_on_saved_regression_even_without_manifest` |
| 25 | Compare full return behavior or prove a specified difference | `compare_finds_difference_or_proves_exact_policy` |
| 26 | Transfer a rule by ID using local observations with a mandatory equivalence proof | `transfer_proves_original_on_whole_domain_before_writing` |
| 27 | Reject circular transfers and mixed sources of examples | `transfer_rejects_circular_reference_and_unexpected_examples` |
| 28 | Expose policy queries and guarded delta previews through read-only MCP | `mcp_exclusions_match_cli_and_block_wrong_deltas` |
| 29 | Expose fill previews without a write operation through MCP | `mcp_fill_previews_cannot_write` |

## Additional evidence

[The policy matrix](../bench/edit/never_matrix.py) uses six comparisons, both Boolean polarities and two logical operators. It checks generated exclusions against the original expression, inverts rules to force violations, and compares concrete probes against independent Python expectations. It also checks interval and complement inference at signed integer boundaries.

[The transfer experiment](../bench/edit/never.py) compares equivalent final source text in two temporary workflows. In the first, the caller requests the example table, sends it in the preview and write requests and requests a separate comparison. In the second, `--from` does the table extraction and comparison inside the tool. Both include the two-phase write. The script runs an additional independent comparison on the second result for verification. That test, post-write audits and fixture cleanup are outside the measured workflow.

| Measured step | cl100k_base request + reply | o200k_base request + reply |
| --- | ---: | ---: |
| Retrieve table | 9 + 27 | 8 + 27 |
| Preview with table | 40 + 21 | 39 + 21 |
| Apply with table | 52 + 13 | 51 + 13 |
| Compare separately | 12 + 10 | 11 + 11 |
| **Four-command total** | **184** | **181** |
| Preview with `--from` | 14 + 27 | 13 + 27 |
| Apply with `--from` | 26 + 13 | 25 + 13 |
| **Two-command total** | **80** | **78** |

This shipping fixture used 56.5% and 56.9% fewer tool-text tokens respectively. Counts include shell quoting, revisions and response newlines. They exclude transport, model usage and initial project setup. The manual path asks the tool to return a whole table. A client that keeps that table locally could incur less overhead. The comparison does not establish a general saving on development tasks. [Full agent trials](AGENT_EDITING.md) measure a different outcome.
