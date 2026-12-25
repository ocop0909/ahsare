# Twenty checks for decision goals

[Usage and scope](GOALS.md) · [Earlier agent trial](AGENT_CHECKS.md) · [Reproduction](../bench/edit/README.md#decision-goals-and-held-out-selection)

The CLI scenarios live in [goals.rs](../crates/ahsare-cli/tests/agent_rules/goals.rs). The [rollback test](../crates/ahsare-cli/src/project_memory/change.rs) injects a rejection after two physical writes in a disposable subprocess. The [goal matrix](../bench/edit/goal_matrix.py) uses a separate Python oracle. The [token fixture](../bench/edit/goals.py) checks two vocabularies against prebuilt CLI replies.

| # | Implemented scope | Evidence |
| ---: | --- | --- |
| 1 | Lower a typed threshold goal to the exact allowed change | Goal matrix across four operators, both directions, guards and limits |
| 2 | Repair direct callers, verify indirect callers | `explain_and_repair_callers` |
| 3 | Generate cases from both partitions | `goal_replay_and_version_comparison`, goal matrix |
| 4 | Explain a failed caller proof with a static path | `explain_and_repair_callers` |
| 5 | Restore both files on post-write validation failure | `rollback_rechecks_all_files` |
| 6 | Share equivalent decision tables by ID | Token fixture and `formula_and_inherit_are_typed` |
| 7 | Reuse project-local aliases with fresh validation | `project_dictionary_expands_only_checked_whole_regions`, token fixture |
| 8 | Rank three prompt formats using the selected BPE vocabulary | Token fixture |
| 9 | Estimate input and longest allowed reply before inference | Token fixture |
| 10 | Choose a method using failures and passes for the same model | Token fixture with synthetic observations and separate model labels |
| 11 | Inherit a live Boolean return through a direct call | `formula_and_inherit_are_typed` |
| 12 | Rewrite and reparse affine Int coefficients | `formula_and_inherit_are_typed`, no arithmetic proof claimed |
| 13 | Rename and add fields with full-array checks and undo | `json_migration_checks_every_row_and_undo` |
| 14 | Replay saved pure decision inputs against the current program | Goal matrix |
| 15 | Compare two labeled versions across all supported input cells | `goal_replay_and_version_comparison` |
| 16 | Grant a single saved MCP application | `mcp_only_applies_approved_request_once`, `stale_mcp_attempt_consumes_grant_and_busy_project_cannot_write` |
| 17 | Assign and release ID batches as a unit | `native_plans_and_transitive_ownership` |
| 18 | Block a change to an assigned caller's dependency | `native_plans_and_transitive_ownership` |
| 19 | Expose Rust-only context, preview, grammar and packing | Native plan and inheritance tests, holdout replay |
| 20 | Freeze a new set of paired choices and score two model sizes | Holdout below |

## Tool measurements

The goal matrix crossed four comparison operators with an unguarded rule, an AND guard and an OR guard. Each combination used four pairs of old and new cutoffs including zero and the signed Int maximum. All 48 changes matched the independent oracle at 780 before/after points. Applying the same revision again was rejected each time. Undo restored all 48 original files including comments.

Eight marked shipping decisions formed two groups. Seven were equivalent and the eighth had a different threshold. We measured the exact response text, including newlines, for eight single-ID packs and one combined pack.

| Vocabulary | Separate replies | Shared reply | Region text | Known alias |
| --- | ---: | ---: | ---: | ---: |
| cl100k_base | 400 | 129 | 9 | 2 |
| o200k_base | 408 | 131 | 9 | 2 |

The reduction was 67.8% and 67.9% in these intentionally repetitive replies. The alias count excludes defining and teaching the alias. There may be no sharing in a project with distinct decisions. These figures measure tool payloads only.

For four checked regions under both vocabularies, the cold forecast was 63 input plus 14 maximum answer tokens for full commands, 49 plus 9 for regions and 54 plus 1 for keys. The first choice was keys. A simulated failed 590-token call moved the selection away from keys for that model while another model retained its initial ranking. A separate simulated history tested selection and revalidation of a key. This checks accounting and selection only. In the [earlier experiment](AGENT_CHECKS.md#model-experiment) one-letter answers had poor accuracy. Keep measuring actual outcomes.

## Held-out model comparison

The [harness](../bench/edit/heldout.py) and score were fixed at [eace1bf](https://github.com/ocop0909/ahsare/commit/eace1bf) before collecting responses. Both models saw a new set of 30 synthetic requests across six templates. A model received the instruction, target and four shuffled alternatives. The expected answer was hidden. The same candidate order was used in both arms. Presentation order alternated. The baseline offered full commands without a grammar. The intervention omitted the fixed prefix and constrained the reply to a listed region using GBNF. This comparison combines two changes.

| Qwen2.5-Coder Instruct | Arm | First correct | Final correct | Unlisted attempts | Calls | Input | Generated | Total |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0.5B | Full | 12 | 12 | 20 | 40 | 4612 | 515 | 5127 |
| 0.5B | Regions | 20 | 20 | 0 | 30 | 2625 | 294 | 2919 |
| 1.5B | Full | 14 | 14 | 0 | 30 | 3305 | 466 | 3771 |
| 1.5B | Regions | 19 | 19 | 0 | 30 | 2625 | 295 | 2920 |

The smaller model used 43.1% fewer tokens and gained eight correct answers. The larger used 22.6% fewer and gained five. All previously correct answers stayed correct in these pairs. Ten and eleven answers respectively were wrong under both formats. No listed answer got a retry. Each unlisted answer got at most one retry with a format reminder and no correctness feedback. Counts include all completed attempts, including failed retries.

| Task family (5 each) | 0.5B full | 0.5B regions | 1.5B full | 1.5B regions |
| --- | ---: | ---: | ---: | ---: |
| Archive age interval | 0 | 4 | 3 | 4 |
| Seat reservation | 2 | 2 | 1 | 1 |
| Temperature alarms | 3 | 4 | 3 | 4 |
| Two isolated build numbers | 0 | 2 | 0 | 0 |
| Ranking penalty | 3 | 3 | 2 | 5 |
| Shard routing | 4 | 5 | 5 | 5 |

The larger model missed all five isolated-number tasks even with a valid grammar. A compiler can check that a region is legal without knowing whether the user meant two points or the entire interval. These are selection tasks with a supplied target and candidates. They do not measure costs of discovering the target, generating alternatives, validating a real repository, sending the grammar, or running an autonomous agent. Five cases per family and two sizes of one model family cannot establish broad savings. Earlier full editing results, including the cost increase, remain in [Agent editing](AGENT_EDITING.md).

## Reproduction details

- The validator for collection was a GitHub-built Ahsare from `035d6a7`. All four alternatives had to be accepted before inference. [Replay](../bench/edit/heldout_replay.py) compares both Python-backed and native CLI menus with the original choices and checks retry eligibility.
- The models were Qwen2.5-Coder Instruct Q4_K_M GGUF at revisions `ebb2015119c907b064c512bf053e945850b5875f` (0.5B) and `f86cb2c1fa58255f8052cc32aeede1b7482d4361` (1.5B). llama.cpp b6500 used one CPU thread, one slot, context 2048, greedy sampling, seed 117, prompt caching off and a 48-token generation limit. Counts are server-reported prompt and predicted tokens.
- The 1.5B server was interrupted after 49 completed arm records. Those records were retained. Collection resumed at the next arm under identical settings and added 11 records. No completed record was replaced. The interrupted request produced no usage report and its partial compute is excluded. Scoring requires all 60 unique records for each model.
