# Infer a rule from examples

Use `ahsare choices --infer` when you have examples but no implementation. It solves a small family of Boolean rules locally. No model request, project execution or file edit occurs. For calling existing helpers instead, see [draft choices](CHOICES.md).

For a finite interval or its complement, select [range mode](FILL.md) explicitly. Use [project exclusions](NEVER.md) to check candidate writes independently of the examples.

## Shipping example

Save this draft in `shop.ahs`.

```ahsare
# @id SHIP
fn ship(premium: Bool, total: Int) -> Bool:
    return ?
```

Provide a header followed by rows. In this example a premium order of 299 fails, a premium order of 301 qualifies, and an ordinary order of 300 fails.

```sh
ahsare choices @id:SHIP --infer --table 'premium,total;true,299=>false;true,301=>true;false,300=>false'
```

```text
ask premium=true,total=300
```

These rows leave different answers possible at 300. Check the requirement or ask the owner. If 300 qualifies, supply that answer too.

```sh
ahsare choices @id:SHIP --infer --table 'premium,total;true,299=>false;true,301=>true;false,300=>false' --case 'premium=true,total=300=>true'
```

```text
premium and total >= 300
```

Replace the question mark with the expression and check the program. The result is unique **within the supported family**. The examples cannot rule out other intended behavior such as a holiday exception or a maximum order amount. Do not silently add an answer to force uniqueness.

## Input and output

- The target is a typed Boolean function with a single `return ?` in an otherwise checkable draft. Use a project ID for local imports, a standalone `.ahs` file, or `-` for stdin.
- Use `--table 'name1,name2;value1,value2=>true;...'` or repeated `--case 'name1=value1,name2=value2=>true'`. Combine one table with extra cases as needed. Name all inputs once. Table order follows the header, independently of parameter order. Use lowercase Boolean values and signed 64-bit integers. Omit whitespace inside each specification.
- Give at least one true and one false result. Up to 32 rows in total, 32 parameters, and 65,536 bytes of table input are supported. Tables can also filter ordinary [choices](CHOICES.md).
- A unique match returns an expression. Multiple matches return one `ask` input. It distinguishes at least two remaining possibilities. More questions may follow. Re-submit all examples each time. The tool holds no session state.
- With `--schema` a unique match returns a JSON Schema string enum with one expression. Ambiguity fails with `E_AMBIGUOUS ask ...`. No guess enters the enum.
- `E_CASE` indicates malformed, conflicting or one-sided examples. `E_NO_RULE` means no rule in this family fits. `E_UNPROVEN` means verification could not justify the result. [Draft byte limits](CHOICES.md#scope) apply.

## Read-only MCP

Use `ahsare_context` with `choices` set to `list` or `schema`, and `infer` set to true. Use `id` for a project or `source` for a self-contained draft.

```json
{"id":"SHIP","choices":"list","infer":true,"table":"premium,total;true,299=>false;true,300=>true;false,300=>false"}
```

```json
{"source":"fn allowed(total: Int) -> Bool:\n    return ?\n","choices":"schema","infer":true,"cases":["total=299=>false","total=300=>true"]}
```

## What is inferred

The search includes a Boolean flag or its negation, two distinct flags joined by `and` or `or` with optional negation of either flag, and one integer comparison `x >= k` or `x < k` optionally joined to one flag or its negation with `and` or `or`. This covers strict and inclusive cutoffs on integers. For example, `x > 299` has the canonical form `x >= 300`. Constants, arithmetic, two-sided ranges, nested guards, strings and external effects are outside this search.

For a rising threshold, a false row imposes `k >= x + 1` and a true row imposes `k <= x`. A falling threshold inverts the labels. If the Boolean guard already determines a row's result, that row either agrees or eliminates the template. Bounds use wider arithmetic to handle 64-bit endpoints. The smallest permitted threshold is one above the minimum integer, excluding constant comparisons.

The solver can stop after finding two behaviors. For a finite gap away from the endpoints it checks adjacent thresholds at the midpoint. The [return verifier](PRESERVE.md) rechecks generated expressions in the original module, replays every row and finds an actual disagreement between alternatives. A failed verification cannot promote a surviving alternative to a unique result.

## Reproduction and tool tokens

Run `python3 bench/edit/infer.py /path/to/ahsare` with a prebuilt CLI and Python's `tiktoken`. The synthetic checks cover 50 threshold fixtures, all 16 two-flag truth tables including unsupported cases, and 110 pairs of signed integer observations in both directions. The CLI integration suite also inserts two inferred expressions into temporary drafts and compares their interpreter outputs with independent expectations.

| Shipping request | Request cl100k / o200k | Reply cl100k / o200k |
| --- | ---: | ---: |
| Three named cases | 43 / 42 | 7 / 7 |
| Same cases in a table | 34 / 33 | 7 / 7 |
| Table and schema | 36 / 35 | 14 / 15 |
| Ask about 300 | 34 / 33 | 7 / 7 |
| Refuse an ambiguous schema | 36 / 35 | 12 / 12 |
| Reject conflicting rows | 40 / 39 | 5 / 5 |
| No matching rule | 40 / 39 | 4 / 4 |

For the same three shipping examples, using a table saved nine tokens on both `cl100k_base` and `o200k_base`. Total command and reply tokens fell from 50 to 41 and from 49 to 40. The measurement counts each shell-quoted command and response including the response newline. It excludes model calls, the draft, transport and the work of gathering examples. These counts do not establish savings on full development tasks.
