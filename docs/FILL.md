# Fill a draft with a verified expression

`ahsare fill` previews a single replacement for `return ?` in a project function with a stable ID. A separate `--apply REV` operation revalidates the preview, checks [forbidden outcomes](NEVER.md) and saved [regression cases](CALLER_CHECKS.md), and records an undo step.

## Infer an interval

```ahsare
# @id AGE
fn eligible(age: Int) -> Bool:
    return ?
```

```sh
ahsare choices @id:AGE --range --table 'age;16=>false;18=>true;120=>true;121=>false'
```

The reply is `ask age=17`. Once the owner confirms the answer, request a checked preview.

```sh
ahsare fill @id:AGE --range --table 'age;17=>false;18=>true;120=>true;121=>false'
```

The first word is the revision, followed by the line and `age >= 18 and age < 121`. Repeat the command with `--apply REV` after reviewing it. Run `ahsare undo` in the same project to restore the draft.

`--range` requires one signed integer parameter and two observed transitions. It sorts observations, bounds both cutoffs using wider integer arithmetic and asks about a split in the wider gap. Three or more transitions cannot fit. A true/false/true pattern yields the complement, for example `age < 18 or age >= 121`. Use `--infer` for [a single threshold or flag logic](INFER.md). With neither flag, [existing helpers](CHOICES.md) and Boolean inputs are considered. The CLI will only fill a single checked answer. A question, multiple expressions, unsupported proof or zero matches cannot authorize a write.

## Transfer behavior without sending the table to the agent

Put this reference and draft in the same project. They can share a module.

```ahsare
# @id OLD
fn reference(premium: Bool, total: Int) -> Bool:
    return premium and total > 299

# @id NEW
fn ship(premium: Bool, total: Int) -> Bool:
    return ?
```

```sh
ahsare fill @id:NEW --from @id:OLD
```

The command extracts boundary observations locally, synthesizes an expression and then proves that the two return values agree across the complete supported domain. The preview includes `same=@id:OLD` only after that proof. A reference that depends on the draft is rejected. Transfer uses `--infer` by default. For a finite interval or its complement, add `--range`. Do not supply examples alongside `--from`. A table is limited to 32 observations. Failure to infer a unique rule stops the transfer.

Use `ahsare compare @id:OLD @id:NEW` on two completed decisions to request the same verification directly. The parameter names, order and explicit types must match. A discrepancy produces a witness. To check a deliberate difference, supply an [exact change policy](PRESERVE.md), for example `--preserve 'premium=true,total=300..499=>true'` when the old rule begins at 500 and the new one begins at 300.

## Operating limits

- Each fill replaces only the question mark on the unique draft return line. The rest of the source, including comments and line endings, stays byte-identical.
- The preview revision covers the indexed project sources, rule file, requested operation and examples. A changed project, dependency, manifest or request can invalidate it. Concurrent filesystem writers can still race. Keep undo enabled and run the command directly.
- A CLI fill checks the candidate against every applicable project rule and all locally saved regression cases. A plain `choices` request is exploratory. The proof covers supported pure Boolean returns, with the [existing restrictions](CALLER_CHECKS.md#scope-of-verification). It does not check overall application behavior.
- Use `--bytes N` to bound the CLI response, including the newline. An undersized reply budget prevents writing.

## Read-only MCP

These are argument objects for `ahsare_context`. The server never applies the plan. It checks project rules but cannot see the CLI's private saved cases.

```json
{"id":"AGE","choices":"list","range":true,"table":"age;16=>false;18=>true;120=>true;121=>false"}
```
```json
{"id":"NEW","choices":"list","fill":true,"from":"OLD"}
```
```json
{"id":"OLD","compare":"NEW"}
```
