# Verify the intended return change

A threshold edit picks a literal. `--preserve` independently specifies exactly which inputs must see a different result. The verifier compares the old and new return expressions before a preview succeeds or a file is written. It never runs project code.

## Example

Save this as `shop.ahs` in a project.

```ahsare
# @id F82
fn free(premium: Bool, amount: Int) -> Bool:
    return premium and amount >= 500
```

```sh
ahsare context @id:F82
ahsare delta @id:F82 'amount>=500' 300 --preserve 'premium=true,amount=300..499=>true'
```

The preview must say `preserve=proved scope=return cells=6`. The two premium values and three amount intervals produce six regions. The following table covers all signed 64-bit amounts.

| Customer | Below 300 | 300 through 499 | 500 or more |
| --- | --- | --- | --- |
| Standard | false → false | false → false | false → false |
| Premium | false → false | false → true | true → true |

Use the revision from the first word of the context or preview. Keep the policy on the write command. To undo, run `ahsare undo` in the same project.

```sh
ahsare delta @id:F82 'amount>=500' 300 --preserve 'premium=true,amount=300..499=>true' --apply REV
```

The check is opt-in per invocation. A revision identifies source content. It does not record an earlier policy or prevent a separate edit without the flag. Existing [revision checks](FUNCTION_CONTEXT.md) still apply.

To check direct or transitive callers too, add [caller policies](CALLER_CHECKS.md). With `--caller`, use the revision from that exact preview. With `--remember`, an ID preview can save a concrete failure as a regression case.

## A counterexample instead of a write

If the user intended to include only 300 through 498, the proposed edit wrongly includes 499. Ahsare returns an input where the rule fails.

```text
E_PRESERVE premium=true,amount=499 expected=same got=false->true
```

The opposite mistake also matters. Suppose the body also contains `and amount != 401`. The policy promises a change at 401 that the candidate fails to deliver. The verifier rejects it even when both endpoints agree.

## Policy syntax

- `same` requires the entire return value to stay unchanged. For example, changing 500 to 300 in `amount >= 500 and amount < 200` preserves the always-false result.
- `premium=true,amount=300..499=>true` requires **every** matching input to change from false to true. Use `=>false` for true to false. All other inputs must keep their old result.
- Combine constraints with commas and omit spaces. Use each parameter at most once. Boolean parameters take `true` or `false`. Integer ranges include both endpoints. Omitted parameters range over all their declared values.
- A selector like `amount>=500` works with more complicated guards. The existing `premium&amount>=500` selector additionally requires that simple guard. A threshold must still be unique and the candidate must pass the existing one-literal AST comparison.

## What the proof covers

For a single typed Boolean return, the verifier accepts Boolean literals and parameters, `not`, `and`, `or`, and comparisons of an integer parameter on the left with an integer literal on the right. Comparisons in the surrounding expression can also use equality or inequality. All parameters must be explicitly typed `Bool` or `Int`. The claim covers inputs in those domains only, with signed 64-bit integers.

For each integer parameter, collect every place a comparison or policy can switch truth value in either version. For example, `x >= k` switches at k and `x > k` switches at k + 1 when that value exists. Equality isolates a single integer. The verifier combines all intervals and Boolean choices. Every allowed subexpression and policy condition is constant on each resulting region. One representative therefore suffices for that whole region. A counterexample is a concrete witness, with no minimality guarantee.

`E_POLICY` means the request is malformed or names the wrong parameter or type. `E_UNPROVEN` means the verifier cannot establish the claim. It refuses calls, contracts on the target, additional statements, unsupported expressions and work beyond its limits of 32 parameters, 256 formula nodes across both expressions and 4,096 regions. Failures do not write source or start undo recording.

The result covers the selected function's return. Review callers with `ahsare memory impact @id:F82`. Integration tests still matter for application behavior, errors, side effects, resource limits and external data.

## Read-only MCP preview

Send these arguments to `ahsare_context`. The alternative address uses `path` and `function` in place of `id`.

```json
{"id":"F82","test":"amount>=500","new":300,"preserve":"premium=true,amount=300..499=>true"}
```

The tool requires both `test` and `new` when `preserve` is present. It returns an error on a counterexample or an unsupported obligation. It has no write operation.

## Reproduce

The language tests in `crates/ahsare-lang/src/context/preserve.rs` check strict and inclusive boundaries, guarded decisions, multiple integer parameters and analysis limits. The CLI tests in `crates/ahsare-cli/tests/project_memory.rs` compare the interpreter's result before, after and following undo. The MCP tests in `crates/ahsare-cli/tests/mcp_check_cli.rs` exercise both addressing modes.

With a prebuilt CLI and Python's `tiktoken`, run `python3 bench/edit/preserve.py /path/to/ahsare`. It counts each shell command string and its response separately, including rejected previews. These counts exclude model reasoning, retries and tool framing.

For the fixed fixtures below, Python's `cl100k_base` and `o200k_base` returned the same counts. Responses include their trailing newline. The command counts use `shlex.join` with `ahsare` as the executable. Changing the path, revision or argument spelling can change the count.

| Preview | Request | Response |
| --- | ---: | ---: |
| Exact premium change | 29 | 32 |
| Wrong upper bound | 29 | 18 |
| Exception at 401 | 29 | 19 |
| Function with a print statement | 29 | 9 |
| Unchanged return | 18 | 31 |
