# Agent tasks from a goal

Development commands for alpha.14. Start with a function marked immediately above its declaration. Ahsare resolves admitted project files using the [project memory rules](PROJECT_MEMORY.md).

```text
# @id Build
fn allow_build(x: Int) -> Bool:
    return true
```

## From words to checked alternatives

```sh
ahsare intent find 'allow build'
ahsare intent manual Build
ahsare intent suggest Build x 3..7 false
ahsare intent solve Build 'x=3,7=>false'
```

- `find` matches marked functions by name, ID and file. A full name or ID match takes precedence. Longer whole words in underscore-separated names receive extra weight. A simple English plural heuristic drops a trailing s on ASCII words of at least four characters, except those ending in ss. Ties are reported. This is a deterministic word search, with a ceiling of 256 markers. Use an explicit `@id:Build` to skip ranking.
- `manual` derives a JSON description from the current sources, with signature, calls, recognized threshold or affine coefficients, whether the isolated evaluator accepts the function, root exclusions and a revision. Omit the query to list all marked functions. It does not generate prose about unknown business intent.
- `suggest` checks up to five interpretations of two ordered integer bounds. It tries both endpoint choices at each end and the two isolated points. The resulting JSON Schema enum contains only distinct supported transitions that pass the current policy and saved cases. Choices can still be wrong for the task.
- `solve` treats the unbraced pair as a question. Here it asks about 4 because excluding only 3 and 7 keeps 4, while excluding 3 through 7 removes it. No choice is applied. If either interpretation fails verification, inspect the diagnostic or use `suggest` for alternatives. Identical results have a null witness.

```sh
ahsare intent solve Build 'x={3,7}=>false' --strict --save
ahsare change --show REV
ahsare change --apply REV
ahsare intent run Build 'x=4'
ahsare undo
```

Use the returned revision for `REV`. Braces in a [change](CHANGE.md) or proof specify up to eight distinct signed integer points on the final axis. They lower to separate regions. An inclusive interval uses `x=3..7`. The usual limit of eight total regions still applies. A [threshold goal](GOALS.md) can also use a word query, for example `ahsare intent solve shipping 'total>=300' --strict --save`. A saved proposal is re-planned on application. Without `--strict`, unlisted callers may change.

## Keep model replies inside the project vocabulary

```sh
ahsare intent mask
ahsare intent pick 'ship=300' --strict --save
```

For a marked shipping rule with `p and n >= 500`, the mask offers `ship` as a permitted function name. Its JSON response contains a GBNF grammar for an existing simple threshold name, an equals sign and one to nine decimal digits. Use that grammar when decoding. The host can pass the completion to `pick` as one argument without a shell. Duplicate eligible names block generation. This format preserves the existing operator, field and flag. A syntactically valid number might be wrong, forbidden or already in effect. The preview checks the current project again. Review before applying the saved revision.

When the task already gives a signed difference, use the existing limit directly.

```sh
ahsare intent adjust 'assignment count' +11 --strict --save
ahsare change --show REV
```

For a marked `assignment_count` with `n <= 256`, the preview requests `n<=267`. Use `-11` to decrease or `=267` to set the limit. The current decision supplies the operator and any Boolean guard. The command rejects negative results, arithmetic overflow and missing signs. It uses the same policy and revision checks as a threshold goal. Check the target when relying on word search.

## Review a change before applying

Put these two lines in `job.txt`.

```text
change @id:Build x={3,7}=>false
pure @id:Build required
```

```sh
ahsare intent risk job.txt
ahsare intent shadow job.txt Build x=3 x=4 x=7
ahsare change job.txt --tests --diff
```

- The `pure` gate requires the selected function to pass the isolated decision check both before and after the edit. The gate is part of the revision. The isolated path admits only supported typed decisions, expands supported Boolean calls and rejects the target's declared capabilities, arbitrary calls, side effects, unknown expressions and unsupported contracts. File, network or database operations cannot run in this subset. This gate does not change ordinary `ahsare run` permissions.
- `intent run` evaluates one named input. `shadow` evaluates the original and proposed decisions under separate interpreters on up to 128 inputs, including for a caller. The interpreters receive only the respective checked, expanded function, without script statements, global initialization or unrelated functions. Each row shows the input and both results. These observations cover just the supplied points.
- `risk` visits named static callers. The score starts at 5 per edited return plus 5 per written file. Each changed caller adds 15 and each unsupported comparison adds 25, capped at 100. Review the named lists. The score is a heuristic. It does not estimate probability. A malformed project or excessive traversal can block the report.
- `intent contrast A B` compares supported decisions with the same signature and returns a differing input with small absolute coordinates, or null when their partitions agree. Large boundary grids fall back to partition representatives. It makes no claim of global minimality.
- `intent shrink failing.txt` removes rows while preserving the original diagnostic text. It repeats until no one row can be removed or only one remains. It accepts up to 32 non-comment rows and never writes files. Line-sensitive diagnostics can prevent further reduction.
- A formula row such as `formula @id:F 3,2@-10..10` checks that both integer operations in the proposed affine expression fit signed 64-bit arithmetic at both endpoints. Monotonicity then covers every integer in that interval. Out-of-domain inputs remain the caller's responsibility. The assertion does not constrain runtime arguments. The older form without a domain retains its structural check only.

## Joining agent proposals

```sh
ahsare intent join blue.txt red.txt --save
ahsare change --show REV
```

Each of two to eight proposal files must pass verification independently. The join operation coalesces overlapping or adjacent ranges with equal results on one Int axis per target. If two outputs disagree on an overlap it reports the target and a conflicting input. The combined plan is checked again. Identical extra statements are deduplicated. For disjoint multidimensional changes use [agent merge](AGENT.md). The existing team assignments still govern application. This command works on proposed change requests, not arbitrary source diffs.

## Completing several drafts

Save a supported Boolean decision before introducing drafts.

```sh
ahsare intent library ship shipping
```

The project-local entry contains a boundary example table and the original decision table. It is independent of the current function body. Choose another label for a new version. Library entries must fit the example and size limits. Use a project memory directory you control.

```text
# @id A
fn discount(p: Bool, n: Int) -> Bool:
    return ?
# @id B
fn allowed(n: Int) -> Bool:
    return ?
```

Save the following as `requests.txt`.

```text
@id:A use shipping
@id:B infer n;9=>false;10=>true
```

```sh
ahsare intent complete requests.txt
ahsare intent complete requests.txt --apply REV
ahsare undo
```

Each example or library draft must be marked and occupy the three-line form above. List each draft once, up to 16. Use `infer` for thresholds and simple flag combinations or `range` for interval examples. Input tables serve as explicit example contracts. Ambiguity blocks the entire write. The solver temporarily substitutes false for other holes and synthesizes independent expressions. It does not solve mutually recursive constraints. The final project must pass source checks for the edited modules, saved cases and exclusions. Library reuse additionally requires full decision-table equivalence to the saved behavior. An example-only inference is unique within the selected family. The revision covers the project, root rules, request and referenced library data. Application uses the project writer lock, assignments, transaction and post-write checks.

An exact Boolean postcondition can also supply the implementation. For the following four-line draft add `@id:C contract` to the request file.

```text
# @id C
fn open_day(n: Int) -> Bool:
    ensures result == (n >= 60)
    return ?
```

This form requires one unconditional equality with the result on the left. The solver derives an expression from the right-hand decision, verifies the emitted expression against its table and retains the original runtime contract. The decision must fit the supported simplifier with at most one Int and one Bool input. Multiple postconditions, preconditions, arithmetic and general theorem synthesis are outside this form. Independent checks that cannot handle contract-bearing functions can still refuse them.

## Paying for context once

```sh
ahsare tokens cl100k_base < job.txt
ahsare tokens o200k_base < job.txt
ahsare agent budget shipping-task 6000 --encoding o200k_base
ahsare agent sync cart ship --encoding o200k_base --task shipping-task
ahsare agent sync cart ship --known REF --encoding o200k_base --task shipping-task
ahsare agent budget shipping-task
```

`tokens` runs in Rust with embedded ranks for ordinary UTF-8 text up to 1 MiB. It includes all input whitespace. Special token spellings are ordinary text. No external tokenizer, Python installation or project is required. The session client still uses Python and SQLite. An explicit BPE request can use the native counter when the Python tiktoken module is absent.

A named budget belongs to one project and vocabulary. Use `--task` on participating agent client calls, excluding administrative `budget` and `cost` commands. The ledger prices the shell-quoted CLI request and reply with its newline, including ordinary failed calls up to the cap. A budget denial rolls back the operation. Refusal notices, calls without the task flag, native commands and external model traffic are outside this ceiling. Do not treat it as a provider billing limit.

The first sync returns `reset`, an ordered array of records. Store the array and the response `ref`. On later requests pass that reference with the same label. If a response contains `reset`, replace the array. Otherwise delete all original zero-based indices in `remove` simultaneously and apply `insert` pairs in the supplied order to the remaining list. A stale reference fails. Omit `--known` to recover. A change of focus retires unrelated entries. Failed-attempt notes expire from the view on revision changes while the full history stays intact. A module fingerprint signals edits even when an interface is unchanged. Up to 16 recent views are retained. The reply limit applies to the whole encoded patch, without silently cutting records.

## Learning from an actual selection

```sh
ahsare agent choose small @id:S 'p=true,n=300..499=>true' 'p=true,n=301..499=>true' --learn
ahsare agent judge TRIAL ANSWER 'p=true,n=300..499=>true'
```

Keep the returned trial ID locally. Give the model the chosen prompt and the task. Pass its exact answer and an independently determined correct region to `judge`. The client checks the project revision, vocabulary and expected candidate before consuming the trial. A wrong or unlisted answer counts as a failure. The stored prompt and actual reply lengths feed the next [method forecast](GOALS.md#vocabulary-and-method-selection). A trial can be scored once. Only the latest 128 pending trials are retained. Use `outcome` for actual provider counts instead of scoring the same attempt twice. The learner depends on reliable reference answers.

[Checks and measurements](INTENT_CHECKS.md)
