# Guard a project with forbidden outcomes

A project can declare Boolean results that must never occur. Ahsare checks the supported return expressions statically, including calls across local imports. This is a gate for specific editing commands and an explicit project audit. The file is maintained by the project owner.

## Start with a business rule

In `shop.ahs`, give the shipping decision a stable ID.

```ahsare
# @id SHIP
fn ship(premium: Bool, total: Int) -> Bool:
    return premium and total >= 500
```

Create `ahsare.never` at the project root using an ordinary editor. The first rule forbids free shipping for ordinary customers at any total. The second forbids it for all customers below 300.

```text
never @id:SHIP premium=false=>true
never @id:SHIP total=..299=>true
```

The value after `=>` is **forbidden**. In [inference examples](INFER.md) the value after `=>` is the **expected** result. Use `never check` to validate the exclusions before trusting them.

```sh
ahsare never check
ahsare never probe @id:SHIP 'premium=true,total=299'
ahsare delta @id:SHIP 'total>=500' 299
```

The last command stops with a counterexample at 299. Changing the proposed threshold to 300 passes both rules. Changing it to 400 also passes. An exclusion leaves all other outcomes open. For an exact change, keep a [return policy](PRESERVE.md) as well.

```sh
ahsare delta @id:SHIP 'total>=500' 300 --preserve 'premium=true,total=300..499=>true'
```

Review the preview, then repeat the exact command with `--apply REV` using the first word of the preview. In a protected project a context revision alone is insufficient.

## Grammar and proof

Each non-comment line is `never @id:ID CONDITIONS=>BOOL`. Blank lines and lines beginning with `#` are ignored. Use lowercase Boolean literals. A condition can be a flag, a signed integer point or an inclusive range. Examples include `premium=false`, `total=-3`, `total=10..19`, `total=..299` and `total=300..`. Combine conditions with commas and no spaces, using each parameter at most once. Omitted parameters range over their full domain. Use `*` alone for all inputs.

Ahsare resolves each ID to a unique checked declaration. It expands supported calls, splits each parameter domain at every relevant boundary in the expression and exclusions, and evaluates one representative of each region. Every predicate is constant throughout each such region. A violation names the rule line, function and concrete input. Opposite exclusions on intersecting regions produce `E_NEVER_CONFLICT`. A malformed, empty or unreadable manifest, duplicate ID, vanished dependency, invalid parameter reference, unsupported body or exhausted budget stops the check.

The [caller verifier](CALLER_CHECKS.md#scope-of-verification) restricts functions to a single pure Boolean return over explicitly typed Boolean and signed 64-bit integer inputs. Arbitrary arithmetic, mutations, contracts, recursion and external effects are outside the proof. Limits include 128 rules, a 65,536-byte manifest, 4,096 regions per decision and 65,536 per audit.

## Find missing rules

| Command after `ahsare never` | What it returns |
| --- | --- |
| `list [@id:ID]` | Manifest entries with line numbers, without resolving the program |
| `check [@id:ID]` | Proof count and covered / total regions. Omit the ID to check the whole manifest |
| `probe @id:ID INPUTS` | Current result and matching lines at one complete input. Reports a gap, coverage or violation |
| `gaps @id:ID` | One example of current behavior in each uncovered region |
| `require @id:ID` | Fails on the first uncovered region or violation |
| `suggest @id:ID` | Proposed exclusions that preserve uncovered behavior. Adjacent equivalent regions are merged |
| `redundant [@id:ID]` | Existing rules covered by the union of other rules |
| `examples @id:ID` | One named observation per region |
| `table @id:ID` | Compact observations on both sides of decision and policy boundaries |

The coverage fraction counts regions. Regions may have very different sizes. A successful `probe` is informational, so use `check` or `require` as a gate. Review suggestions against the requirements. They describe the current behavior, including any bugs. Add only reviewed lines to the manifest. Remove redundant rules **one at a time** and check again, since duplicates can each cover the other. Tables stop at 32 rows instead of sampling a larger product. Outputs can be requested with `--json` and bounded with `--bytes N` (1 to 65,536, default 4,096 including the CLI newline).

## Enforcement boundaries

- The CLI root is the nearest Git project or the current directory when no Git root is found. Run from the project root. Project-addressed `delta` and [fill](FILL.md) verify every manifest target against the proposed sources. The preview revision binds the checked project source map, manifest and proposed operation. Even an unrelated source change may require a new preview. The CLI repeats checks on application and consults local regression cases. A standalone file delta in a protected project must use a project address.
- `edit` refuses to change the manifest. For indexed Ahsare files in a protected project it checks the combined candidate before the first write. New Ahsare files in that project must be created separately. Existing edit semantics still apply to unmatched instructions and filesystem failures. Concurrent writes can still race. These checks do not provide filesystem isolation.
- Ordinary `choices` is an exploration tool. Use `fill` for the project-checked preview. External editors, shell commands, `undo`, `run` and plain `check` do not enforce this policy. Protect the file with normal repository permissions and review. Run `ahsare never check` after external changes. It fails when no manifest exists.
- In MCP, set `AHSARE_MCP_ROOT` to the project root. The read-only `ahsare_context` tool accepts `{"never":"check"}`, `{"never":"gaps","id":"SHIP"}` and `{"never":"probe","id":"SHIP","point":"premium=true,total=299"}`. Other modes use the same names as the CLI. ID-addressed delta and fill previews check the manifest. MCP does not read the CLI's private saved regression cases. Recheck with the CLI before writing.

See the [acceptance checks and reproducible measurements](AGENT_RULES_CHECKS.md).
