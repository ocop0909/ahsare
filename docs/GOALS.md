# Editing a decision from a goal

This guide covers the development branch for alpha.14. A goal names a checked Boolean threshold and its desired cutoff. It does not require the old literal, pathname, line or full expression. The compiler derives the exact set of inputs allowed to change.

```text
# @id SHIP
fn free(premium: Bool, total: Int) -> Bool:
    return premium and total >= 500
```

```sh
ahsare behavior record @id:SHIP old
ahsare goal @id:SHIP 'total>=300' --strict --tests --diff --save
ahsare change --show REV
ahsare change --apply REV
ahsare behavior record @id:SHIP new
ahsare behavior compare @id:SHIP old new
ahsare behavior replay @id:SHIP old
ahsare undo
```

Replace `REV` with the first field of the preview, or use `--json` and read `revision`. This goal allows only premium orders with totals 300 through 499 to change from false to true. Quote operators in the shell. The field and operator must match a supported direct comparison with a nonnegative Int cutoff. Supported operators are `>=`, `>`, `<` and `<=`. One typed flag joined by `and` or `or` is optional. Repeating the same cutoff returns `E_UNCHANGED`.

## Callers and exact checks

- Without `--strict`, the target policy, project exclusions and saved cases are checked. Use `--strict` to require the same return from other reachable static callers. A failed Boolean proof can include a witness and a path such as `via=main.ahs:deal->main.ahs:vip->main.ahs:ship`. Both ends need IDs for this trace. Ask for the shortest static path with `ahsare behavior origin @id:DEAL @id:SHIP`.
- `--repair` implies strict checking. It takes one goal and can rewrite up to 15 direct callers with stable IDs. It derives each affected caller's original Boolean decision from its truth table and verifies the whole result, including transitive callers. The repair supports at most one Int and one Bool input per rewritten caller. **This freezes the old rule in the caller.** For example, a VIP wrapper that used to call the shipping function can become `return total >= 500`. It will no longer track future shipping changes. Review `--diff` first. Use an explicit [caller policy](CHANGE.md) when a caller should follow the change.
- `--tests` on a preview emits before/after cases from both partitions. It covers each threshold transition and its representable neighbors, flags, zero and signed extremes. `ahsare behavior tests @id:SHIP` uses the current decision. A preview exceeding the byte budget fails before saving. Increase `--bytes` up to 65536.
- The verifier partitions typed inputs of supported pure returns. A comparison over every partition cell is exact within this subset. The generated examples are a separate debugging aid. Neither operation runs arbitrary source. Unsupported expressions, too many cells (over 4096) or excessive output fail closed.

## Reuse and formulas

Send one row per operation to `ahsare change FILE` or `ahsare change -`. These rows illustrate independent operations.

```text
goal @id:SHIP total>=300
inherit @id:EXPRESS @id:SHIP
formula @id:FEE 3,2
```

- `inherit` replaces a single Boolean return with a direct call to a different function in the same module. Typed parameters must match, including names. The checker verifies equality to the updated parent. Future parent changes flow through the call.
- `formula` sets the scale and offset of a single-argument Int function to nonnegative integers. The example generates `x * 3 + 2`. Input shapes are the parameter, an optional multiplication by a constant and an optional constant offset. The compiler checks the typed expression and reparses the coefficients. **It does not prove arithmetic equivalence or absence of overflow.** A formula contributes zero to the proof count. Decision snapshots and `--tests` exclude arithmetic. A contract or an unsupported strict caller can block the edit.
- The row `repair @id:SHIP total>=300` requires `--strict` and a single change target. All writes reuse [the change transaction](CHANGE.md). They reread the expected files and policy and recheck saved cases and exclusions before finalizing the undo journal. An error triggers rollback and a byte comparison with the originals. Inspect the files if restoration itself reports `E_ROLLBACK`. This is not crash recovery or isolation from arbitrary external editors.

## Behavior history and compact context

`behavior record @id:SHIP LABEL` stores a new immutable label in the local project memory directory. List labels with `behavior versions @id:SHIP`. The table stores values across Boolean and signed Int input cells. It supports checked Boolean decisions and constant Int or Str branches. The result strings use Ahsare literal spelling. A changed input signature prevents comparison.

`behavior compare @id:SHIP A B` compares the two saved tables on their common refinement and emits one representative per differing cell. `behavior replay @id:SHIP A` evaluates the old and current tables on a shared set of boundary inputs. This history covers pure return values only. It cannot replay network calls, file effects or runtime events. Deleting the project memory deletes its labels.

```sh
ahsare agent native context @id:SHIP
ahsare agent native preview @id:SHIP 'premium=true,total=300..499=>true'
ahsare agent native grammar @id:SHIP 'premium=true,total=300..499=>true' 'premium=true,total=301..499=>true'
ahsare agent native pack @id:SHIP @id:EXPRESS
```

These four commands use Rust without Python. `grammar` filters up to 32 proposed changes and emits a JSON Schema enum. `pack` groups up to 16 IDs by proven return equivalence, even with redundant cuts. Each pair consists of the IDs and one table. Each axis gives the name, Boolean flag and ordered lower bounds. The first axis varies fastest. This view preserves return behavior and omits implementation details and unrelated project rules. Retrieve the full agent context when policy or effects matter.

## Vocabulary and method selection

The optional [agent client](AGENT.md) needs Python 3.11+ and SQLite. The optimizer can use Python tiktoken or the embedded [Rust counter](INTENT.md#paying-for-context-once). Use the same model label and encoding for a forecast and its observations.

```sh
ahsare agent define vip 'premium=true,total=300..499=>true'
ahsare agent encode 'premium=true,total=300..499=>true'
ahsare agent expand '~vip'
ahsare agent preview @id:SHIP '~vip'
ahsare agent estimate small @id:SHIP '~vip' 'premium=true,total=301..499=>true' --encoding o200k_base
ahsare agent choose small @id:SHIP '~vip' 'premium=true,total=301..499=>true' --encoding o200k_base
ahsare agent outcome small regions fail 82 12 --encoding o200k_base
```

Aliases are local to the project. Quote the tilde to avoid shell expansion. An alias covers one whole specification and never expands recursively. `encode` uses it only when shorter in the current unit. Defining an alias stores text. The compiler checks it on use. A model must already know its meaning or pay for a definition.

`estimate` and `choose` filter candidates against the current project. They compare full command lines (`plain`), fixed-target regions (`regions`) and single-key replies (`keys`). The caller selects `cl100k_base` (default) or `o200k_base`. No silent byte approximation is used for forecasts. Counts cover only the proposed prompt fragment and the longest listed valid reply. Add the user task, chat wrapper, tool overhead and any extra model text separately. The model label isolates history and does not infer a tokenizer.

For each method the score is `(historical input + historical output + current fragment + longest reply) / (historical passes + 1)`. The prior represents one success at today's bound. All recorded failures count toward the numerator. The example outcome is illustrative. Feed real usage and verified success from the host. This heuristic pools tasks for the same project, method, model and encoding. It can misrank dissimilar tasks. `agent cost` separately meters CLI traffic.

Send only the chosen `prompt` plus the task to the model. Validate its reply against the list. For keys call `agent select REF KEY` with the returned `ref`. For regions use `agent preview @id:SHIP REGION`. For full commands pass the exact listed line to `change -`. Always preview before applying. Selection never writes source.

## Ownership and one approved MCP write

```sh
ahsare team assign blue @id:SHIP @id:EXPRESS
ahsare team list
AHSARE_AGENT_ID=blue ahsare change --apply REV
ahsare team release blue @id:SHIP @id:EXPRESS
```

Assignments persist in project-local memory. A conflicting batch assignment fails as a unit. A change to an assigned function or any dependency it statically calls requires the same agent ID. A project writer lock serializes participating writes. A competing writer gets `E_BUSY`. These are cooperative conventions for agents sharing a trusted memory directory. They do not authenticate users or block editors, `undo`, `delta` or `fill`.

By default `ahsare mcp` offers no change application. From the project root, inspect a saved preview, then start a dedicated process for that revision.

```sh
ahsare goal @id:SHIP 'total>=300' --strict --diff --save
AHSARE_MCP_ROOT="$PWD" ahsare mcp --allow-apply REV
```

The host passes the first field of the preview in place of `REV`. The client calls `ahsare_apply` with only `{"revision":"REV"}`. It cannot supply a path, text or shell command. The first matching attempt consumes the permit even when a stale source, policy, case or owner blocks the write. The CLI recomputes the plan under the same checks as a local apply. A new process requires explicit host approval again. Use trusted private memory and undo directories outside the project. The revision is a freshness check, not an authentication secret.

## Flat JSON data migrations

Put the following in `plan.json` and use an array like `[{"id":7,"x":"A"}]` in `users.json`.

```json
{"from":{"id":"Int","x":"Str"},"to":{"id":"Int","name":"Str","vip":"Bool"},"rename":{"x":"name"},"add":{"vip":false}}
```

`ahsare migrate plan.json users.json` previews the full transformed rows, schema and revision. Treat its output as private data. `ahsare migrate plan.json users.json --apply REV` rewrites only the data file and supports `ahsare undo`. The revision covers both names and both file contents. Both files must be ordinary root-level files named with a short ASCII identifier and `.json`. Limits are 64 KiB for the plan, 4 MiB each for input and output and 64 fields per object. Only exact flat rows of Bool, signed Int and Str are supported. Missing fields, duplicate keys, collisions, type changes, extra fields and silent drops are refused. Output is normalized JSON. No database or external service is contacted.

[Acceptance checks and model evidence](GOAL_CHECKS.md)
