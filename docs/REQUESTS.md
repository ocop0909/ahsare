# Bilingual requests for an agent

Development feature for alpha.14. The optional [agent client](AGENT.md) requires Python 3.11+ with SQLite. The Rust CLI checks the proposed edit. No model or network service is required. The request grammar handles a limited set of Turkish and English sentences about marked integer thresholds.

For grouped requests, native queries and verified writes, see [local operations](LOCAL.md).

## One shipping request

Start in a project containing a `.git` directory and this `cart.ahs`.

```text
# @id S
fn shipping(premium: Bool, total: Int) -> Bool:
    return premium and total >= 500
```

Name the behavior and its stored unit once. Ask which rule applies and preview a change.

```sh
ahsare agent term @id:S TRY 'ücretsiz kargo' 'free shipping'
ahsare agent rank 'ücretsiz kargo'
ahsare agent rank 'premium=true,total=499=>false'
ahsare agent understand "Premium müşterilerin ücretsiz kargo sınırını 500 TL'den 300 TL'ye indir. Diğer hiçbir şeyi değiştirme."
```

The plan identifies `@id:S`, `premium=true` and `total>=300`. It includes the current limit, the proposed value, a changed input, a native revision and a local reference. In this example the order at 300 qualifies after the change. With premium false, the original return is preserved throughout the checked domain. The proof covers the supported Boolean rule. It cannot certify the business meaning of a term or the user's intent.

Equivalent requests in this project include the following.

```sh
ahsare agent understand 'only for premium customers, reduce free shipping from 500 TL to 300 TL'
ahsare agent understand 'ücretsiz kargo (sadece premium) sınırını %40 azalt'
ahsare agent understand 'set free shipping (only premium) to 30000 kuruş' --tokens 96
```

Without a matching guard, a clear target or a supported operation, the reply includes an `ask` question. A mismatched starting value, incompatible unit, fractional result, contradictory direction or out-of-range value also requires clarification. A native policy violation can return an error such as `E_NEVER`. None of these commands writes source files.

### Review, save and apply

Use the returned `ref` for REF. The handoff can be read by another local session sharing the same agent store. Always check the target and guard before accepting it.

```sh
ahsare agent relay REF
ahsare goal @id:S 'total>=300' --strict --tests --diff --json --save
ahsare change --show REV
ahsare change --apply REV
ahsare undo
```

Compare the saved revision with the preview's `revision`. Stop on a mismatch. REV is that native revision, distinct from REF. A changed project, exclusion policy or glossary invalidates a local handoff. A saved native request uses its explicit target and condition independently of the glossary. Application checks its revision and the current project rules again. See [return changes](CHANGE.md) for proof boundaries and undo.

## Vocabulary and search

- `agent term @id:ID UNIT LABEL...` registers one to eight local phrases. Use `agent terms` to list them and `agent unterm @id:ID` before replacing a record. Term collisions are refused. Labels follow the marked ID across function renames. Check them if an ID is reassigned.
- Use the exact registered phrase, marked function name or explicit ID in a request. Unregistered targets default to count units. Ranking also considers partial word overlap, caller names, signature words and unit hints. A ranked suggestion alone cannot authorize an edit. Search results show up to three candidates with evidence.
- `agent rank 'n=81=>false'` filters isolated threshold decisions with the same argument names by their actual result. This runs the [isolated evaluator](INTENT.md) in projects with at most 32 marked functions. It reports the match count and up to three matching IDs. One matching point cannot establish equivalence.
- The grammar uses Unicode NFC, lowercasing and whitespace normalization. Use `(only premium)` or `(sadece premium)` immediately after the term for an AND guard. For an OR guard the editable side has a false flag, e.g. `(only !disabled)`. The customer phrasing above uses the real Boolean parameter name. An unsupported qualifier can cause a question.
- The client uses the local agent database. Terms, plan summaries and attempted replies can be sensitive. Store them in a private directory. Up to 128 recent proposals are kept. Deleting a term does not physically erase earlier records.

## Operations

In this table X stands for the target phrase, including its scope where applicable. N is a nonnegative amount. For relative adjustments the old operand is the literal cutoff in the source.

| English | Türkçe | Operation |
| --- | --- | --- |
| set X to N | X sınırını N yap | Set cutoff |
| increase X by N | X sınırını N artır | Add |
| reduce X by N | X sınırını N düşür | Subtract |
| decrease X by 40% | X sınırını %40 azalt | Subtract a fraction of the existing cutoff |
| reject N or more for X | X için N ve üzerini reddet | First rejected integer is N |
| allow X up to N | X için en fazla N | Inclusive upper bound |
| allow X below N | X için N altı | Exclusive upper bound |
| allow X at least N | X için en az N | Inclusive lower bound |
| allow X above N | X için N üzeri | Exclusive lower bound |

The planner preserves the existing field and comparison operator. On an integer `n <= 80` rule, rejecting 101 or more produces `n<=100`. The same instruction on `n < 81` produces `n<101`. Switching from an upper to a lower bound requires a separate edit.

Stored units are `count`, `ms`, `s`, `min`, `h`, `B`, `KiB`, `MiB`, `TRY` and `kurus`. Source phrases accept forms such as `minutes`, `dakika`, `TL` and `kuruş`. A missing unit means the stored unit. A dot or comma is a decimal separator with up to six fractional digits. Do not use thousands separators. Conversion uses rational arithmetic. Currency exchange and implicit rounding are unsupported.

## Small handoffs and corrections

```sh
ahsare agent brief REF local-model --encoding o200k_base
ahsare agent retry REF 'shipping=301' --encoding o200k_base
ahsare agent brief REF local-model --encoding o200k_base
ahsare agent retry REF 'shipping=300' --encoding o200k_base
ahsare agent economy local-model --encoding o200k_base
```

A host can send the brief's `prompt` to a model and return its exact answer as one argument. Do not evaluate generated text in a shell. The short answer here is `shipping=300`. An incorrect 301 triggers a counterexample at 300 with the active guard. A wrong name yields the expected name. A duplicate answer is refused. A matching answer or two distinct attempts close the proposal. The same request and snapshot reuse the same local reference. An answer never authorizes a source write.

For each model label and encoding, the client chooses among a short suggestion, explicit scope and a witness. It minimizes observed token volume plus the estimated next exchange, divided by previous matches plus one. `economy` reports recorded brief and reply sizes per exact match. This measures agreement with the checked suggestion. It excludes transport, repeated rejected submissions and other model messages. Choose an explicit BPE encoding for token accounting. Without a tokenizer or explicit encoding the client may count bytes.

`understand --tokens N` drops ranking evidence, then witness details, then redundant fields to fit the reply. A plan always retains the target, scope, old cutoff, unit, goal, proof type, revision and reference. An insufficient cap returns `E_BUDGET`. The cumulative [task budget](INTENT.md#paying-for-context-once) is available separately.

[24 acceptance checks and measured results](REQUEST_CHECKS.md)
