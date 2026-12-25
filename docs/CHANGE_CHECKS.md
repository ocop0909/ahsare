# Acceptance record for return changes

[Usage, semantics and limits](CHANGE.md) apply throughout. Each row points to an integration test in [agent_rules/change.rs](../crates/ahsare-cli/tests/agent_rules/change.rs), run by GitHub Actions. The tests work in disposable projects.

| # | Capability | Check |
| ---: | --- | --- |
| 1 | Select a single threshold replacement from the desired return difference | `literal_preserves_crlf_comment_and_final_newline_state` |
| 2 | Derive the adjacent integer for a strict comparison | `strict_inequality_and_two_targets_in_one_file` |
| 3 | Add an isolated true interval with signed endpoints | `interior_island_and_negative_hole` |
| 4 | Exclude a single negative input from an existing decision | `interior_island_and_negative_hole` |
| 5 | Change an outcome using only a Boolean parameter | `boolean_only_and_open_ranges` |
| 6 | Accept one-sided intervals with typed Boolean guards | `boolean_only_and_open_ranges` |
| 7 | Prove every input in the region flips and every other result stays fixed | `no_partial_transition_or_wider_change` |
| 8 | Preserve comments, CRLF and missing final newline in a previewed edit | `literal_preserves_crlf_comment_and_final_newline_state` |
| 9 | Reject effectful functions before editing | `unsupported_body_is_never_rewritten` |
| 10 | Apply two changes to the same module from a request file | `strict_inequality_and_two_targets_in_one_file` |
| 11 | Accept a stdin batch and restore multiple files with one undo | `two_files_share_a_revision_and_undo` |
| 12 | Check explicit examples on original and final snapshots | `bad_assertions_overlaps_and_limits` |
| 13 | Refuse duplicate targets, malformed input and oversized requests | `bad_assertions_overlaps_and_limits` |
| 14 | Authorize exact changes in named callers | `strict_checks_transitive_imports_and_named_caller_goals` |
| 15 | Follow static callers through aliases and transitive local imports in strict mode | `strict_checks_transitive_imports_and_named_caller_goals` |
| 16 | Detect interference when one edited function calls another | `joint_proof_catches_interference_between_edits` |
| 17 | Enforce root exclusions and reject a nested policy boundary | `no_partial_transition_or_wider_change`, `nested_manifest_is_never_bypassed` |
| 18 | Replay private regression cases added since preview | `saved_case_added_after_preview_blocks_apply` |
| 19 | Save, display and forget request data scoped to a project | `saved_request_isolated_across_projects_and_forgotten` |
| 20 | Replan a saved request using only its short revision | `two_files_share_a_revision_and_undo` |
| 21 | Bind revisions to source, manifest, request text and strict flag | `stale_input_policy_request_or_options` |
| 22 | Prevent writes with a tampered request or disabled undo | `cache_tampering_and_disabled_undo_are_blocked` |
| 23 | Preflight every target including Unix hard links before the first write | `linked_second_file_stops_batch_before_first_write` |
| 24 | Return source-free JSON metadata and enforce a success reply budget before side effects | `bounded_reports_exclude_source_by_default` |
| 25 | Report a machine-readable failure and a concrete input | `json_failure_includes_a_concrete_counterexample` |
| 26 | Expose a read-only MCP preview with an optional line diff, budget and exclusions | `mcp_checked_preview_without_writes_or_private_state` |
| 27 | Cross-check generated returns on 32 input tuples for two decisions before, after and after undo | `interpreter_agrees_on_nested_guard_and_threshold_after_undo` |

## Reproduce with the portable GitHub artifact

```sh
python3 bench/edit/change_matrix.py /path/to/ahsare
python3 bench/edit/change.py /path/to/ahsare
```

The [matrix](../bench/edit/change_matrix.py) compares independent Python expectations to static Ahsare probes after edits. It exercises four inequality operators, both directions, AND and OR guards, islands and holes including both signed integer limits. Each change must reject a second application and undo must restore the original bytes.

The [cost fixture](../bench/edit/change.py) needs tiktoken. It changes the same premium shipping threshold across 1, 4 and 12 independent modules. Both methods have the original threshold available, require an exact return transition and check the same exclusion manifest. Each single delta is previewed then applied with the revision. The batch sends the goals once over stdin and applies the saved revision. Both arms check identical final source bytes.

The retry variant asks for one extra endpoint in the first goal. It counts the failed command and diagnostic plus the corrected workflow. All totals include shell-quoted requests, stdin when used, stdout and stderr. Harness setup, byte checks, undo, shell transport, model reasoning and other conversation tokens are excluded. This fixture measures tool text for repeated similar decisions. It cannot establish full-session cost savings. See the [earlier agent trials](AGENT_EDITING.md) for whole-session results including losses.

## Results

The GitHub [portable build](https://github.com/ocop0909/ahsare/actions/runs/51792581156) at `460e79e8124b` passed 32 edits, 652 probes, 32 repeated-change refusals and 32 undo byte comparisons. The cost fixture produced the following totals. Each pair is **individual delta → saved change batch**.

| Files | Failed first attempt | Calls | cl100k_base | o200k_base |
| ---: | :---: | ---: | ---: | ---: |
| 1 | No | 2 → 2 | 147 → 85 | 144 → 83 |
| 1 | Yes | 3 → 3 | 193 → 130 | 190 → 127 |
| 4 | No | 8 → 2 | 569 → 130 | 569 → 128 |
| 4 | Yes | 9 → 3 | 615 → 220 | 615 → 217 |
| 12 | No | 24 → 2 | 1702 → 250 | 1702 → 248 |
| 12 | Yes | 25 → 3 | 1748 → 460 | 1748 → 457 |

For 12 files without a retry, cl100k_base request text fell from 809 to 205 tokens and replies from 893 to 45. With a retry the batch resent all 12 goals. Its requests rose to 393 tokens and replies to 67. The improvement includes shorter receipts, revision reuse and grouping. Both methods have a known target ID and require no source discovery in this fixture.
