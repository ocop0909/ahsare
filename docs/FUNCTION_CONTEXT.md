# Ahsare 0.4 • Function context and integer thresholds

A caller deciding how to use a function needs its signature and obligations. A maintainer changing a cutoff needs the exact comparison. Both queries below use the compiler on a standalone Ahsare file. Neither runs the program.

## One request to read, one to change

Save this as `shop.ahs`.

```ahsare
fn free(premium: Bool, amount: Int) -> Bool:
    return premium and amount >= 500
```

```sh
ahsare context shop.ahs free 512
ahsare delta shop.ahs free 'premium&amount>=500' 300
```

For a unique project function, replace `shop.ahs free` with `@free` in both CLI commands. With `# @id F82` directly above its declaration, `@id:F82` also follows renames and moves. These project addresses support local imports. [Project memory](PROJECT_MEMORY.md) explains how to review callers and how imports affect revisions. Explicit `FILE FN` queries and MCP requests with a path use a standalone source.

The first word of either response identifies the input file revision. Review the intended rule, then pass that word as REV. An agent that has already read the context can skip the preview.

```sh
ahsare delta shop.ahs free 'premium&amount>=500' 300 --apply REV
ahsare undo
```

- For a standalone source, the revision is the first 16 hexadecimal digits of the BLAKE3 digest of the complete source. Even a comment edit invalidates it. This detects stale input before the write. It supplies neither a lock against simultaneous writers nor a persistent symbol ID.
- The budget defaults to 1024 UTF-8 bytes. A successful response fits within that many ordinary byte-level BPE tokens. Actual counts depend on the tokenizer. CLI output includes its final newline in the budget. Protocol framing and errors are separate.
- `?` means no explicit type. `!` before a parameter marks possible in-place mutation, including through another call. `uses` lists declared capabilities. Empty brackets do not establish purity.
- The signature and its preconditions and postconditions stay together. Optional records show comparisons, direct callers and signatures of direct callees declared in the file. `omitted N` counts skipped records. Increase the budget on `E_BUDGET`. Use `look` when you need the actual branching logic or call sites.
- In a typed Bool function with a single return and no contracts, `rule premium&amount>=500` includes the guard. Use the complete selector to require that guard. A changed guard, extra statement or unsupported expression gives `E_GUARD`. The `|` form means OR. For this subset, one Bool parameter and one Int comparison partition the declared input space. AND depends on the threshold only when the guard is true, OR only when false. The return changes exactly on the reported interval in that branch. This says nothing about callers or untyped inputs.
- The selector names a comparison with a variable on the left and a plain decimal integer on the right. Allowed operators are `<`, `<=`, `>`, `>=`. Use a nonnegative replacement in signed 64-bit range. No match or multiple matches stop the operation. For bounded work the compiler tries at most eight candidate positions on the source line.
- A candidate must pass the static checker and produce exactly the expected parsed program after changing one literal. For a general body, `return=unknown` makes the limit explicit. The integer interval `int-diff=[300,499]` describes where that comparison changes truth value. Whether the function reaches it depends on its other conditions. Contracts, examples and callers can still fail at runtime. Run the relevant tests before accepting the change.

## Check an intended change

Use [`--preserve`](PRESERVE.md) before `--apply` to require an exact return change or unchanged behavior. For example, `--preserve 'premium=true,amount=300..499=>true'` also rejects missing changes inside the interval. Keep the flag on every write that needs the check.

Use [caller policies](CALLER_CHECKS.md) for additional return checks across imports. With `--caller`, apply the first word of the exact preview as the revision, including the same policies in order.

## MCP

For a project rule marked `# @id F82`, call `ahsare_context` with `{"id":"F82"}` to read its checked context or `{"id":"F82","impact":true}` for transitive callers. The ID form reads eligible local modules under the MCP root. It never writes a baseline. Each file is limited to 64 KiB, the total to 8 MiB, and the walk to 100,000 entries. Impact analysis counts repeated imports towards a 64 MiB analysis budget. Check `unchecked` for incomplete coverage.

Use `ahsare_context` with `{"path":"shop.ahs","function":"free","bytes":512}`. Add `"test":"premium&amount>=500","new":300` for a checked preview. The tool uses the server's existing relative path, canonical root and file size checks. It does not expose a write operation.

## Reproduction

Run `python3 bench/edit/context.py /path/to/ahsare` with a prebuilt CLI and Python's `tiktoken`. The interpreter checks premium and ordinary orders at 299, 300, 499 and 500 before and after the edit. An additional 288 comparisons cover all four operators, both guards and both directions across 18 inputs each. Every edit is undone and the original bytes compared.

The token comparison counts each request independently for every top-level function in four example files, including each main function. A full file is counted again for each standalone request. A session retaining earlier reads could reuse them. The responses give different information. This measures only returned text, excluding prompts, model output, retries, tool definitions and caching. It cannot establish total agent cost.

| Tokenizer | Full file | look | context | Reduction vs look |
|---|---:|---:|---:|---:|
| cl100k_base | 5513 | 1880 | 635 | 66.2% |
| o200k_base | 5464 | 1838 | 633 | 65.6% |

Measured with tiktoken 0.14.0 on the 16 independent queries above. On o200k_base the summary for main in contracts.ahs cost 134 tokens against 133 for look.
