# Agent workflow

Ahsare can keep decisions between sessions, return a small checked interface, and narrow a model's choices to specific verified changes. The compiler and verifier work without a model.

[Task budgets, incremental views and feedback](INTENT.md#paying-for-context-once) can share the same project-local store.

[Bilingual requests](REQUESTS.md) use the same local store for business terms, checked threshold previews, handoff and response accounting.

## Start a session

Inside a project with a `.git` directory, mark functions with a unique `# @id NAME` immediately before the definition. See [project memory](PROJECT_MEMORY.md) for root and scan rules.

```sh
ahsare memory dna
ahsare agent context @id:SHIP --tokens 180 --encoding o200k_base
ahsare agent context shipping --tokens 180
ahsare agent note @id:SHIP 'Keep the retail gate unchanged'
ahsare agent failed @id:SHIP 'premium=true,total=300..500=>true'
ahsare agent handoff next 'Confirm whether 300 qualifies'
ahsare agent resume next
ahsare agent history @id:SHIP
ahsare agent forget 1
```

- `memory dna` prints a fresh JSON map of admitted Ahsare modules, file hashes, checked functions, direct calls, project IDs, declared capabilities, contracts and root exclusion rules. An exclamation mark identifies a lent argument. `uses` is a declaration. It does not certify purity. An unchecked module carries a reason and contributes no inferred signatures. Bodies are omitted. Treat contracts and paths as project data.
- `agent` uses an embedded Python client. It requires Python 3.11+ on PATH and SQLite in the standard library. The [native context, preview, grammar and pack commands](GOALS.md), `memory dna`, `change` and MCP APIs do not need Python. The [native BPE counter](INTENT.md#paying-for-context-once) supports explicit token budgets without the Python tiktoken module. Installing `tiktoken` accelerates repeated counts. It may download its vocabulary on first use. The project is processed locally.
- With tiktoken available, metering defaults to `cl100k_base`. Choose `--encoding o200k_base` for that vocabulary. Without the module, commands run in byte mode unless a vocabulary or token limit was requested. Explicit `--encoding bytes` disables the tokenizer. A token budget never uses a byte estimate.
- Context accepts an ID or search words. An exact name ranks above a name fragment, followed by a path hit. A tie asks for an ID. The selected interface and relevant root exclusions, including rules on reachable callers, stay together. The client adds private history, direct dependencies and callers as complete records. It reports omitted records. The budget counts the final newline. Insufficient space for mandatory records gives `E_BUDGET`. Diagnostics are separate.
- Repeating the same query with `--known REF` returns `same REF` if the reference still matches. The reference binds the source revision, relevant records, tokenizer and budget. Keep the prior response to reuse it.
- A handoff stores a next step, module hashes, ID locations, a rules digest and a note cursor. Reusing the label replaces that checkpoint. Resume shows differences, currently reachable affected IDs, unchecked modules and newer notes. Review removed callers separately with `memory save` and `memory` when needed.
- A failed entry is a user-recorded warning. An exact match on the same project revision blocks `agent preview` with `E_REPEATED`. A changed revision permits reconsideration. Use `history` for record numbers. Notes follow the explicit ID, so avoid recycling it.

The private database is stored under the project key in the [memory directory](PROJECT_MEMORY.md). Keep this directory outside source control. Notes, failed proposals, handoffs and saved choices can contain sensitive text. The database is local and unencrypted. `forget` removes a note logically. Keep backups private.

## Review a change

```sh
ahsare agent preview @id:SHIP 'premium=true,total=300..499=>true'
ahsare agent ask @id:SHIP 'premium=true,total=300..499=>true' 'premium=true,total=301..499=>true'
ahsare agent repair @id:SHIP 'premium=true,total=300..500=>true'
ahsare agent merge first.txt second.txt
```

These modes do not write source files. Add `--strict` to check reachable callers. See [return changes](CHANGE.md) for the proof boundary.

- Preview reduces a failed transition to its code, ID and witness when available. Type errors can name the required result type. Use native `change --json` for full diagnostics.
- Ask takes two verified alternatives and returns one typed input on which the requested outcomes differ, or `same` within the supported domain. It explores up to 4096 region representatives and reports a limit if undecided. A `keep` answer retains the original result. It cannot infer business intent.
- Repair tries trimming either end of a closed integer interval by one unit, up to eight candidates. Every suggestion is checked again. A suggestion changes the requested scope and needs review.
- Merge takes two to eight UTF-8 request files. Each must pass alone. Changes to the same ID are combined as disjoint regions. The whole batch must also pass. Overlap, interference or a joint policy failure can yield `E_CONFLICT`. Keep the returned request bytes intact for revision-checked application. This is a joint review without a persistent write lock.

## Constrain generation

```sh
ahsare agent grammar @id:SHIP 'premium=true,total=300..499=>true' 'premium=true,total=301..499=>true'
ahsare agent grammar @id:SHIP 'premium=true,total=300..499=>true' 'premium=true,total=301..499=>true' --gbnf
ahsare agent grammar @id:SHIP 'premium=true,total=300..499=>true' 'premium=true,total=301..499=>true' --keys
ahsare agent select REF B
```

Provide up to 32 candidate specifications. The default result is a JSON Schema string enum of the checked request lines. Use `--regions` to omit the shared `change @id:ID` prefix in every choice when the client has already selected the target. Restore that prefix before CLI validation. `--gbnf` emits a GBNF root rule for raw command text. `--keys` returns a compact menu, its grammar and a reference. Only the latest 32 menus per project are retained. Pass the grammar to a compatible decoder. `select` rejects a stale or unknown reference and rechecks the chosen request. It returns a preview. An allowed choice can still be wrong for the task.

For a reviewed single change use `ahsare change @id:SHIP 'premium=true,total=300..499=>true' --apply REV` with the same strict setting. For a combined request pass the exact bytes on stdin to `ahsare change - --apply REV`. The usual policy, freshness, private case and undo checks still apply.

## Measure the interaction

```sh
ahsare agent meter -- context @id:SHIP
ahsare agent meter --encoding o200k_base -- never check
ahsare agent cost
```

The client records aggregate counts by operation and unit for requests, replies and failures. Meter forwards read-only queries and previews for context, look, never, choices, compare, delta, fill and change. Stdin and write or memory flags are excluded. Requests count the shell-quoted CLI invocation. Replies count emitted text with a newline. Meter reports the wrapper exchange, including the wrapper arguments. It excludes internal subprocess traffic, the contents of file arguments, unwrapped commands, parser or initialization failures and the cost query itself. These are tool traffic totals. For total model usage and external pricing, use [paired trials](../bench/edit/README.md).

[Twenty checks and the model trial](AGENT_CHECKS.md)
