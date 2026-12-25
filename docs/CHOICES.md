# Choose a checked return expression

An agent knows which functions are in scope only after resolving imports. It may still need a business decision when two functions have identical signatures. `ahsare choices` checks a small set of possible return expressions and can show an input on which the answers disagree. It makes no writes and never runs the draft.

Use [fill](FILL.md) for a checked write, `--range` for one finite interval or its complement, and [never](NEVER.md) to inspect forbidden outcomes.

To synthesize a fresh rule, use [inference from examples](INFER.md). Both modes accept `--table` or MCP `table` to avoid repeating input names.

## Decide a boundary

Save these functions in `rules.ahs`.

```ahsare
fn high(n: Int) -> Bool:
    return n >= 500

fn low(n: Int) -> Bool:
    return n >= 300
```

Draft this function in `app.ahs` in the same project.

```ahsare
import "rules" as r
# @id SHIP
fn ship(total: Int) -> Bool:
    return ?
```

The marker is draft input to `choices`. Replace the question mark before running the program. Ask from the project directory.

```sh
ahsare choices @id:SHIP
```

```text
r.high(total)
r.low(total)
ask total=300 1=false 2=true
```

The last line gives one distinguishing input. The first expression returns false at 300 and the second returns true. The numbers refer to one-based line positions in this reply. Resolve the question against a requirement or ask the owner. If 300 qualifies, run

```sh
ahsare choices @id:SHIP --case 'total=300=>true'
```

The answer is `r.low(total)`. Fill the hole with that expression and check the resulting program. With `total=300=>false` the answer is `r.high(total)`. To select among more alternatives, repeat `--case` with each known answer. An answer must give every parameter once, for example `member=true,total=300=>true`. Values are Boolean or signed 64-bit integers. No spaces are needed inside the argument.

## Constrain a generator

Add `--schema` to get a JSON Schema for the expression string. A client with enum support can use this as a field schema in a structured generation request. For example, the positive case gives

```json
{"type":"string","enum":["r.low(total)"]}
```

This interface provides the allowed strings. The client must enforce the schema, use the decoded string as the expression, and check again after any source change. The CLI does not change model sampling or write the selection. The enum excludes the question line.

Use `ahsare choices draft.ahs` or `ahsare choices -` for one self-contained draft without imports. The project form uses a [unique ID](PROJECT_MEMORY.md) immediately above the function and reads the current local import graph. The draft must have one line whose trimmed text is exactly `return ?`. The ID must identify that function. For MCP, call `ahsare_context` with one of these argument objects.

```json
{"id":"SHIP","choices":"list"}
```
```json
{"id":"SHIP","choices":"schema","cases":["total=300=>true"]}
```
```json
{"source":"fn pass_flag(ok: Bool) -> Bool:\n    return ?\n","choices":"list"}
```

Use a project ID under `AHSARE_MCP_ROOT` or send a standalone draft in `source`. Cases are local to the request. The [saved regression registry](CALLER_CHECKS.md) is independent.

## Scope

- The target is a single return with an explicit Boolean result and typed Boolean or integer parameters. The generator considers Boolean parameters and calls to named Boolean functions with up to eight arguments. It forwards distinct parameters by exact type, including reordered arguments. When no Boolean parameter exists, it can also bind Boolean arguments to constants.
- Each completion is reloaded and statically checked using the actual source spelling. The [return verifier](PRESERVE.md) expands only supported pure decisions. It excludes recursive calls, effects, contracts, unsupported arithmetic and other bodies outside that subset. Supplied examples filter candidates. Passing examples cannot establish an unstated business rule.
- The list is ordered lexically. A question compares the first option with the first distinguishable alternative. Equivalent choices may coexist without a question. The input is a witness, with no promise of global minimality.
- Search limits include 32 examples, 64 candidate strings, 4,096 argument combinations attempted across prefixes and 32 MiB of cumulative source loading. Existing verification limits also apply. `E_NO_CHOICE` means no supported candidate survived. `E_CASE` flags a malformed or conflicting example. `E_LIMIT` indicates exhausted search resources.
- `--bytes N` or MCP `bytes` bounds a successful reply to 1–65,536 bytes, default 1,024. The CLI counts the trailing newline. Insufficient space returns `E_BUDGET need=N` without cutting a list or schema.

## Reproduce

Run `python3 bench/edit/choices.py /path/to/ahsare` with a prebuilt CLI and Python's `tiktoken`. The fixture adds a helper with an incompatible parameter and another with a print statement. It checks both answers, schema output, error paths and unchanged sources. Tokens are counted separately for each shell-quoted command and its response, including the response newline. This experiment excludes the cost of drafting code, model reasoning and transport.

| Step in this fixture | Request cl100k / o200k | Reply cl100k / o200k |
| --- | ---: | ---: |
| Get options and a distinguishing input | 8 / 7 | 19 / 19 |
| Filter by one known answer | 17 / 16 | 4 / 4 |
| Request the filtered schema | 19 / 18 | 12 / 13 |
| No matching expression | 17 / 16 | 5 / 5 |
| Response exceeds budget | 12 / 11 | 8 / 8 |
| Reject a mistyped example | 16 / 15 | 10 / 10 |

With the positive answer known up front, one filtered request and reply took 21 / 20 tokens. Asking for options first and then filtering took 48 / 46 tokens in total. These are different workflows. Supply known examples on the first request. The numbers use `cl100k_base` and `o200k_base` and do not estimate whole-agent savings.
