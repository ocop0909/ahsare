# Historical repair protocol, round 1

This is a custom experiment on [SWE-bench Verified](https://huggingface.co/datasets/princeton-nlp/SWE-bench_Verified), not a leaderboard submission. The original task descriptions and code are public. Prior exposure during model training is possible. The published preview CLI predates this selection.

1. Pin the dataset, CLI, inference binary, model weights and container image by digest. Select every original test-split patch with one Python file, one hunk, one deletion and one addition. Keep dataset order. The search trial covers all 71 cases in 9 repositories. The executable repair trial covers all 17 such cases for SymPy. The target file is given to both arms. The line number, reference patch, test patch and assertions are withheld from the prompt.
2. Use the same normalized first line of the issue for retrieval. The baseline uses Okapi BM25 across 21-line passages at a stride of 10 with duplicate lines suppressed. The other arm uses the published Ahsare look command. Both have a 4,000-byte maximum. Measure the visibility of the removed line after trimming indentation. Report duplicate lines separately because a text match alone cannot locate a repeated line.
3. On the exact upstream checkout, apply the test patch. Require the named regression to fail before and pass after the reference patch. Require the first three listed existing tests (or all if fewer) to pass in both. Report unsupported environments separately and show the whole denominator. Use pytest in a network-free, read-only container. Do not send project code to a hosted model.
4. Run Qwen2.5-Coder-3B-Instruct Q4_K_M on the runner CPU. Alternate arm order by task index. Give the same full report, path, output grammar and 160-token generation cap to both arms, temperature zero, seed 117, prompt caching off. Only the retrieved view differs in the first prompt. Require one unique trimmed old line and a nonempty replacement with the same indentation. The baseline writes that replacement directly. Ahsare edit must produce the identical expected bytes for the proposed edit or the attempt stops.
5. Give a failed arm one more attempt with the original prompt, previous output and a generic test or edit failure. Each time start from original source. Require the regression and all sampled controls to pass. Exact reference matches are a secondary measure. Store only counts, public IDs, status codes and hashes.
6. Count all model inputs and outputs, including failed attempts. Report first-try and final successes, paired wins/losses, tokens per successful repair and paired 95% bootstrap intervals over task IDs (10,000 draws, seed 117). A zero denominator is undefined. No savings claim if accuracy falls, an arm solves nothing, or the interval includes zero. A test pass covers only the named checks. It is not proof of equivalence or a full repository fix.

Do not tune round 1 on its outcomes. Any later change must be labelled exploratory on these IDs and evaluated on fresh tasks before making claims.

## New retrieval mode, round 2

The 71-case search in round 1 missed four more targets with the released CLI than with passage BM25. Do not mix the following result into that trial or its repair scores.

The new command accepts an entire report on stdin and a known path. Compare it with passage BM25 on the same full report and also report the two title-only controls. Apply a 4,000-byte limit to all four. Before scoring, take every other single-file, single-hunk Python task from the same frozen dataset. Exclude round-1 IDs and patches without a nonblank deleted line that appears exactly once after trimming in the original file. The primary metric is visibility of the first such deleted line. Record all exclusions, and how many distinct unique removed lines are visible in each view. No model or proposed fixes in round 2. A larger recall at a higher cost must disclose both numbers.

## Exploratory full-report repairs

Repeat the 17 SymPy tasks with both retrievers using the entire report. Compare BM25 with the new CLI at 3c4ec08, under the same byte limit, model, prompts, retries and grading as round 1. Keep this paired result separate. These are reused IDs, so it cannot establish independent generalization.

## Transport control

Supply the correct before and after lines of all 71 original tasks to the public preview in isolated directories. Compare the edit payload including its path with a zero-context Git patch verified with git apply --unidiff-zero. Measure o200k_base payload only, exact resulting bytes and exact undo. Report all rejections or unexpected bytes. No retries. These are known answers and measure transport only. A shorter payload cannot establish lower model costs or independent task success.

## Exploratory grammar constraint

The first nine completed title-only tasks produced no acceptable replacements. On all 17 reused IDs, compare the full-report Ahsare arm with its constrained version. Keep the same report, prompt, source view, model, retry policy and grading. Only the old line in the output grammar changes. Allow exactly the nonempty, stripped, unique source lines visible in that view, except the reserved ellipsis. Use no patch or test to construct the grammar. Measure match failures, tested candidates, test successes and total inference tokens. This follow-up can diagnose failure modes on these IDs. Fresh tasks are still needed to claim a benefit.

Correction during replay. One of the 71 one-addition, one-deletion patches moves a line across two others (django__django-15851). The first replay stopped at that record because it assumed a single changed position. Retain the ID and encode the entire contiguous changed span for both formats. Keep the original search result untouched. All 17 SymPy reference changes are single-position replacements.

## Exploratory context for repeated lines

Three unchanged files in the transport control had repeated lines. Rerun all 71 cases starting from the original sources. Before sending the edit, include the shortest preceding context that makes the old span unique after stripping whitespace, up to 32 lines. Keep context, original indentation and paths in the count. Require exact bytes and undo. This tests a helper on known patches with observed failures, with no inference. Report the first control separately.

## Native replication

The development CLI implements the preceding-context rule with edit --pack. Feed each approved file on stdin, require the original to stay intact, compare the emitted bytes with the helper, run edit then undo, and compare the entire replay file with anchored.jsonl. This checks implementation parity on the same IDs.
