# Local decisions without a model

`ahsare local` answers questions and prepares edits on marked, pure Boolean thresholds. Native commands use Rust and the existing verifier. `local say` adds a Turkish and English adapter using isolated Python 3.11+ and its standard library. No model selection, credentials or external inference is needed. An unresolved request stops with a question or a diagnostic.

## Start with two rules

In a project with a `.git` directory, save this as `limits.ahs`.

```text
# @id A
fn cap(n: Int) -> Bool:
    return n <= 80
# @id B
fn partner(n: Int) -> Bool:
    return n < 101
```

```sh
ahsare local implies @id:B @id:A
ahsare local align @id:A @id:B
```

The first answer includes 81 as a counterexample. The partner accepts it and the cap rejects it. The second command proposes `n<=100` on A. It takes account of the exclusive upper limit on B. To apply, repeat the exact command and append the returned revision.

```sh
ahsare local align @id:A @id:B --apply REV
ahsare undo
```

Successful JSON replies include `model_calls` equal to zero. This states the command's execution path. It does not measure work done by an external caller. A host should read `status` and route it as follows.

| Status | Host action |
| --- | --- |
| `answered` | Use the returned result directly. |
| `ready` | Review the changes, skipped targets, proofs and revision. |
| `applied` | Record the change. Use normal project undo if needed. |
| `unchanged` | No source edit is necessary. |
| `ask` | Show the question and stop. There is no revision to apply. |

A nonzero exit reports an error on standard error. Do not retry unverified text as a command. Pass each argument as data without shell interpolation.

## Queries

All intervals use inclusive endpoints. A returned interval is an array of two signed 64-bit endpoints or null when empty. Use an integer-preserving JSON reader for large values. Counts are decimal strings because the full domain has 18446744073709551616 members.

| Command after `ahsare local` | Result |
| --- | --- |
| `show @id:A` | Compared field, comparison, literal, active guard and accepted and rejected intervals |
| `test @id:A 79 80 81` | Boolean values in order, at most 64 inputs |
| `count @id:A 75..85` | Six accepted, five rejected |
| `nearest @id:B 107 true` | 100, or null when the desired side is empty |
| `edges @id:B` | The cutoff and its representable neighbors with results |
| `overlap @id:A @id:B` | Intersection of accepted intervals |
| `gap @id:A @id:B 0..110` | Values accepted by neither, 101 through 110 |
| `implies @id:B @id:A` | Whether every accepted input of B is accepted by A, with a witness on failure |

Queries address the original source snapshot. Binary operations compare numeric inputs with the same field name. Check that the input units correspond. Native operations have no unit dictionary.

## Edits

The following examples each start from the original two rules. All edit commands preview by default.

| Command after `ahsare local` | Expected effect |
| --- | --- |
| `set @id:A 75` | Replace the literal with 75 |
| `scale @id:A 3/4` | Exactly 60, refuse a fractional result |
| `ceil @id:A 30` | Round the literal up to 90 |
| `floor @id:A 30` | Round the literal down to 60 |
| `clamp @id:A 60..70` | Bring the literal into range at 70 |
| `tighten @id:A 5` | Reduce the accepted upper bound to 75 |
| `relax @id:A 5` | Increase it to 85 |
| `align @id:B @id:A` | Preserve B's strict operator by proposing `n<81` |
| `offset @id:A @id:B -10` | Set the accepted edge of A to 90 |
| `swap @id:A @id:B` | Propose `n<=100` and `n<81` in one transaction |
| `allow @id:A 70..90` | Change just 81 through 90 |
| `deny @id:A 50..90` | Change just 50 through 80 |
| `deny @id:A 3,7,3,200` | Exclude only 3 and 7, skipping duplicate or already rejected points |

Cutoff edits preserve the operator. Tightening a lower bound raises the cutoff and relaxing lowers it. Ratios require a nonnegative numerator and a positive denominator. Rounding steps and change distances must be positive. Computed literals must fit a nonnegative signed 64-bit integer. Align, offset and swap require both comparisons to face the same direction. Offset adds to the peer's accepted edge, independently of direction.

`allow` and `deny` accept one interval or up to eight distinct points. Interior exceptions may turn a simple comparison into a composite expression. The broader [change verifier](CHANGE.md) can handle more expressions than the local threshold reader. After such an edit, use `intent run` or `intent manual` for inspection. Further local threshold operations can fail with `E_THRESHOLD`.

## Joint conditions

```sh
ahsare local batch 'set @id:A 99' 'align @id:B @id:A' 'require @id:A 99 true' 'require @id:B 81 false'
```

All calculations use the same starting snapshot. Here B is aligned to the original 80. The two assertions run against the combined proposed result. A repeated write to a target, a failed assertion, a changed unlisted caller or a forbidden outcome blocks the batch. A batch accepts at most 32 rows and 16 distinct edit targets. Use `--apply REV` at the end of the repeated command. One undo journal covers every edited file. The revision covers the project location, source snapshot, root policy, exact arguments, translated statements and, for `say`, glossary contents. The normal [writer checks and limits](CHANGE.md#review-and-apply) apply, including cooperative ownership and best-effort rollback. No crash-atomic filesystem guarantee is implied.

## Scoped shipping changes

Add a marked decision to the example project.

```text
# @id S
fn shipping(premium: Bool, total: Int) -> Bool:
    return premium and total >= 500
```

```sh
ahsare local show @id:S
ahsare local scale '@id:S[premium=true]' 3/5
ahsare local batch 'relax @id:S[premium=true] 200' 'require @id:S[premium=true] 300 true'
```

A simple AND guard selects the true branch. For `disabled or n <= 80`, the editable branch would use `[disabled=false]`. Only `show` can omit the guard for a guarded rule. Ranges and results refer to the selected branch. The other branch remains unchanged. Each supported rule must have one Int input with an optional Bool guard, no extra parameters, no effects or contracts, and a single supported comparison against an integer literal. The verifier reparses the result and checks the requested difference and preservation of other returns in the supported domain.

The following alternative uses [the bilingual grammar](REQUESTS.md). The optional vocabulary setup uses the existing agent client.

```sh
ahsare agent term @id:S TRY 'ücretsiz kargo' 'free shipping' --encoding bytes
ahsare local say "Premium müşterilerin ücretsiz kargo sınırını 500 TL'den 300 TL'ye indir. Diğer hiçbir şeyi değiştirme."
ahsare local say 'reduce free shipping (only premium) by 40%' 'increase cap by 10'
ahsare local say 'set free shipping to 300'
```

The last request lacks a scope. The response is a question, without a write or an automatic model call. Up to 16 quoted requests can be proposed together. The adapter opens the local term database read-only when present. It runs with Python site packages and user paths disabled, refuses Python socket events and calls only the current CLI for project data and checks. This is a local parser with a controlled vocabulary. It cannot infer arbitrary business rules. Each sentence must independently pass a strict preview before the combined native check. A group that requires interdependent edits may require the native batch form instead.

[Acceptance results](LOCAL_CHECKS.md)
