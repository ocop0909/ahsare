# Check callers and keep a regression case

A change to one function can have different effects at different call sites. `--caller` attaches a separate [return policy](PRESERVE.md) to a direct or transitive caller. `--remember` converts a counterexample from a rejected preview into a local regression case. Both operate on checked expressions without executing project code.

## Three files, two promises

In `rules.ahs`, give the shipping rule a [stable ID](PROJECT_MEMORY.md).

```ahsare
# @id S1
fn free(premium: Bool, amount: Int) -> Bool:
    return premium and amount >= 500
```

In `cart.ahs`, the arguments occur in a different order.

```ahsare
import "rules" as rates
fn quote(n: Int, member: Bool) -> Bool:
    return rates.free(member, n)
```

In `app.ahs`, each caller fixes the customer type.

```ahsare
import "cart" (quote)
# @id REG
fn regular(total: Int) -> Bool:
    return quote(total, false)
# @id VIP
fn special(total: Int) -> Bool:
    return quote(total, true)
```

Run `ahsare memory impact @id:S1` to see who calls the rule. The regular customer's result must stay fixed for every total. For premium customers the result must switch from false to true for exactly 300 through 499, inclusive. Use the **caller's** parameter names in its policy.

```sh
ahsare delta @id:S1 'amount>=500' 300 \
  --preserve 'premium=true,amount=300..499=>true' \
  --caller @id:REG same --caller @id:VIP 'total=300..499=>true'
```

A successful preview includes `callers=proved:2`. To write, repeat the same command with `--apply REV` using the **first word of this preview**. A caller preview binds the target, edit, policies in order and the checked source closures. A plain context revision cannot authorize that request. A changed caller or dependency can invalidate the revision even if the threshold file stayed identical. The CLI repeats the checks before writing. There is still a race with simultaneous filesystem writes.

## Learn from a rejected change

Suppose an agent proposes 299. Ask for the same caller results, this time saving a counterexample if one exists.

```sh
ahsare delta @id:S1 'amount>=500' 299 \
  --caller @id:REG same --caller @id:VIP 'total=300..499=>true' --remember
```

This command fails with `E_PRESERVE` and identifies `total=299` at `@id:VIP`. It records the expected return `false` and leaves the sources untouched. Try the following in a fresh session.

```sh
ahsare memory cases
ahsare memory test
ahsare delta @id:S1 'amount>=500' 299
```

The current code passes the saved case. The last preview fails with `E_REGRESSION` even though it omits both caller policies. The 300 proposal passes. A repeated counterexample with the same ID, inputs and expectation reuses the case. Conflicting expectations require review.

- `--remember` requires a project ID target, a preview and at least one policy. It saves only the first concrete counterexample. Syntax errors, unsupported expressions and stale writes cannot generate cases.
- If the requested change is missing, the recorded expectation is the requested new result. In that situation `memory test` may fail on current code until a correct change is made. If the change falls outside the requested region, the expectation is the old result.
- Each case is **one input and expected output**. Passing it cannot establish a full policy. Keep `--preserve` and `--caller` on edits requiring proof. The first failing case stops the check. A missing ID, a changed parameter name or type, an unsupported body or an invalid registry also stops the check.
- CLI project-addressed `delta @name` and `delta @id:ID` previews and writes check saved cases against the proposed sources. Standalone `FILE FN` queries, arbitrary file edits, undo and MCP do not consult the registry. Run `ahsare memory test` after external edits. Use `memory cases --json` to inspect the inputs and `memory forget CASE` with the exact case key to retire an obsolete expectation. Saving a new source baseline leaves the cases in place.
- The registry is local to the same canonical project root and [data directory](PROJECT_MEMORY.md#storage-and-scope) as the baseline. Its separate `.cases.json` file contains IDs, parameter names, Boolean and integer inputs and expected results. Keep it private. Limits are 128 cases and 1 MiB. A lock serializes updates and a verified temporary file replaces the previous registry.

## Scope of verification

The verifier resolves local imports from each selected caller, substitutes typed parameter references and literal arguments, and checks both versions over the finite input partition. Alias and selective imports are supported. Each named caller must actually reference the target through the supported call graph. Selecting an unrelated function or the target itself is an error.

A request accepts up to eight distinct callers with explicit IDs. Each expanded function must have one Boolean return, explicitly typed Boolean or signed 64-bit integer arguments and no contracts. Recursive calls, effects, dynamic dispatch and arbitrary argument expressions are outside the supported subset. Expansion stops at 16 nested functions or 256 visited expression nodes per version. The [return policy limits](PRESERVE.md#what-the-proof-covers) also apply. Only selected return values are covered. Review other callers, effects and integration behavior separately.

## Read-only MCP

Use `ahsare_context` with project IDs. Order the caller policies as in the CLI preview.

```json
{"id":"S1","test":"amount>=500","new":300,"callers":[{"id":"REG","preserve":"same"},{"id":"VIP","preserve":"total=300..499=>true"}]}
```

The server does not read or write local regression cases. It can return a witness. Use the project CLI to opt into saving it by repeating a rejected preview with `--remember`.

## Reproduction

Run `python3 bench/edit/callers.py /path/to/ahsare` with a prebuilt CLI and Python's `tiktoken`. The experiment uses a temporary project and a separate process for each command. It includes a rejected preview, automatic replay, an intervening import edit, a checked write, undo and a renamed caller. It reports command and reply tokens separately. These measurements do not include model usage or protocol overhead.

| Step in this fixture | Request cl100k / o200k | Reply cl100k / o200k |
| --- | ---: | ---: |
| Reject and remember the 299 proposal | 39 / 38 | 32 / 32 |
| Replay one case | 5 / 4 | 4 / 4 |
| Reject 299 again without caller flags | 15 / 14 | 24 / 25 |
| Preview 300 for both callers | 37 / 36 | 49 / 49 |
| Apply the checked preview | 51 / 50 | 23 / 23 |

The counters use `cl100k_base` and `o200k_base` on shell-quoted commands and individual replies including their newline. The write receipt identifies the preview and reports both counts. Repeating the full preview on write took 52 reply tokens in this fixture at `b036918`. These numbers depend on the inputs, case key and revision.
