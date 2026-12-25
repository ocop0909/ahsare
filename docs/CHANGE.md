# Compile a return change

An agent can describe exactly which inputs must flip a checked Boolean result. The preview needs a stable ID and the desired difference. It needs no file name, source expression or old literal.

```text
# @id SHIP
fn free(premium: Bool, total: Int) -> Bool:
    return premium and total >= 500
```

```sh
ahsare change @id:SHIP 'premium=true,total=300..499=>true' --diff --save
ahsare change --show REV
ahsare change --apply REV
ahsare undo
ahsare change --forget REV
```

Replace `REV` with the first field of the preview. This example replaces 500 with 300. For premium customers the return must change from false to true for **every** integer from 300 through 499 inclusive. For every other input the return must stay the same. Asking for 300 through 500 fails at 500 because the old decision was already true. Use `--json` for the revision, edit locations, selected methods and proof counts, or an error code and diagnostic on stderr. A failed proof includes a concrete counterexample when available.

[Decision goals](GOALS.md) add `goal`, `repair`, `inherit` and `formula` rows, boundary examples and version comparison.

[Intent planning](INTENT.md) adds sets of isolated integer points, pure decision gates, bounded affine operations, caller risk and shadow comparisons.

## Request format

The short form takes one quoted region. For several decisions use `ahsare change task.txt` or `ahsare change -` with standard input. Each statement occupies one line. Blank lines and lines beginning with `#` after trimming are ignored. The following request assumes that VIP calls SHIP with premium true and REG calls it with premium false.

```text
change @id:SHIP premium=true,total=300..499=>true
before @id:SHIP premium=true,total=300=>false
after @id:SHIP premium=true,total=300=>true
prove @id:VIP total=300..499=>true
prove @id:REG same
```

- `change` edits a single return. Repeat it with other IDs for a joint change. Only one `change` or `prove` per function is allowed.
- `prove` checks a named return against its original behavior after the **whole** batch. This can guard any supported ID. It does not assert a call edge.
- `before` and `after` require one concrete value for every parameter, in any order. They check the original and final snapshots respectively.
- A region joins named fields with commas for logical AND. Omitted fields cover their full domain. Boolean fields take `true` or `false`. Signed 64-bit integers accept a point, `lo..hi`, `..hi` or `lo..`. At least one field is required. `=>false` requires true to become false.
- `--strict` follows named static callers through local imports transitively. Every unlisted reachable caller must have an unchanged supported return. It rejects modules that fail to load in the admitted project, unsupported reachable bodies and excessive traversal. An explicit `prove` can authorize a different precise transition. Without this flag the proof covers the explicit targets plus separate manifest and case checks.

## Multiple regions, scalar values and simplification

Use a vertical bar between disjoint regions on one line. The proof checks their union and every remaining input. Any intersection is rejected, even when both requested results match. There is a limit of eight regions per target.

```text
change @id:SHIP premium=true,total=300..349=>true|premium=true,total=700..799=>false
change @id:FEE total=300..499=>5
change @id:LABEL total=300..499=>"express"
simplify @id:REDUNDANT same
```

For `Int` and `Str` outputs the verifier accepts single returns with constant leaves and conditional expressions over the supported Boolean guards. No calls, contracts or arithmetic are supported in these scalar returns. A scalar change requires the old value to differ everywhere inside each region. It generates an explicit conditional, rechecks its types and compares both trees over the complete partition. A string result is a JSON-quoted label of at most 256 UTF-8 bytes containing letters, digits, dot, underscore or hyphen. Use signed integers representable by the language parser. `before`, `after`, private Boolean cases and `never` remain Boolean-only. A caller that cannot be expanded stops a strict change.

`simplify @id:ID same` recognizes a pure Boolean expression with at most one integer and one flag. It derives contiguous integer intervals, merges equivalent branches and proposes a shorter expression only if the full original return proof succeeds. This can inline a supported helper. Review the diff before applying. Shorter here means fewer source bytes. Token savings depend on the vocabulary.

The [agent client](AGENT.md) can ask for a distinguishing input, preview checked alternatives, emit a grammar or combine two agents’ requests.

## How a preview is checked

The compiler resolves IDs in the original snapshot, prefers a single verified comparison literal replacement and falls back to adding a typed guard to a single-line `return`. An island of new true inputs uses `(old) or (region)`. A new false region uses `(old) and not (region)`. Terms come from checked parameter names and parsed values. Duplicate fields, invalid intervals and unsupported expressions fail closed. The compiler reparses the combined edits, checks surrounding structure and proves the final returns with the [partition verifier](PRESERVE.md). A batch may fail even when each edit would pass in isolation.

The Boolean proof covers pure Boolean return values for the supported combination of typed flags, integer comparisons, logical expressions and expandable calls. It excludes effects, recursion, contracts, arbitrary arithmetic, dynamic dispatch and top-level behavior. Discovery is limited to the admitted project sources. It makes no claim about external consumers. Guard synthesis can grow the expression and eventually exhaust the proof limit. There is no model call or execution of the project during planning.

The CLI checks [project exclusions](NEVER.md) and replays private [regression cases](CALLER_CHECKS.md) on the final candidate. It rejects targets under a nested policy. With `--diff` the preview includes only changed return lines, which can include comments. The default CLI success reply cap is 4096 bytes including the final newline. Set `--bytes N` between 1 and 65536. An over-budget reply prevents saving, applying or forgetting. Diagnostics are separate. Requests are limited to 16384 bytes, 64 statements and 16 changed functions. Strict traversal admits up to 128 functions including the changed roots. Project, expansion and 4096-cell proof limits also apply.

## Review and apply

By default preview writes nothing. Repeat the request and original options with `--apply REV` to apply without saving, omitting output-only `--diff`. Alternatively add `--save` to the preview and use `--apply REV` alone. Saved requests retain the exact input including comments and the strict flag under the project key in the [memory directory](PROJECT_MEMORY.md). Keep this directory private. A saved request stays until explicitly forgotten. `--show` displays stored data without revalidating it.

The revision binds the request bytes, strict flag, admitted project files and root exclusion text. A saved request is looked up by project. Treat the revision as a freshness check. It conveys no authority. Apply rebuilds the plan and reruns the current checks. It requires undo enabled, preflights every target and rechecks file contents before each write. Unix targets with hard links are rejected. A single undo journal covers the batch. A write failure triggers best-effort rollback and a content check. `E_ROLLBACK` means inspect the files manually. Concurrent writers and system crashes can interrupt a batch. There is no filesystem-wide lock or crash-atomic transaction.

## MCP

`ahsare_context` accepts this read-only request under `AHSARE_MCP_ROOT`.

```json
{"change":"change @id:SHIP premium=true,total=300..499=>true","strict":true,"diff":true,"bytes":1024}
```

It checks the admitted sources and root policy. MCP has no access to the private request cache or regression cases. Its default reply budget is 1024 bytes. Use the CLI for final validation and writes.

See [acceptance checks and token measurements](CHANGE_CHECKS.md).
