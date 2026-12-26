# Preview a change in English or Turkish

[Türkçe](README_TR.md) · [Results and limits](../../../bench/intent/README.md) · [50 goals](../../../docs/AI_INTENT.md)

This experimental adapter edits existing integer thresholds in isolated Boolean functions. The parser, arithmetic, examples, question selection, training and prediction run in Ahsare. Node.js handles the project, local state and transport. The native CLI checks the proposed edit with `change --strict`. There is no network model call.

## Try it on a copy

Use Bash, Node.js 20+ and a GitHub Actions development CLI from this branch. From the repository root, set `CLI` to the full executable path. The empty Git marker keeps the example project separate.

```bash
demo=$(mktemp -d)
cp -R examples/ai/intent/shop "$demo/shop"
mkdir "$demo/shop/.git"
export AHSARE_INTENT_DIR="$demo/state" AHSARE_MEMORY_DIR="$demo/memory" AHSARE_UNDO_DIR="$demo/undo"
node scripts/intent.mjs "$CLI" "$demo/shop" <<'JSON'
{"op":"plan","lang":"en","text":"Reduce free shipping for gold members by 40%. Leave other members unchanged."}
{"op":"plan","lang":"tr","text":"Altın üyeler için ücretsiz kargoyu 500 liradan 300 liraya çek. Diğer üyeler aynı kalsın."}
JSON
```

Both return the same revision, separate preview references and zero model calls. The guard stays `gold=true`. Each test is `[input, before, after]`. The points below sample the guarded branch. The operation retains the existing guard.

| Total in TRY | Gold before | Gold after | Other members before and after |
|---:|:---:|:---:|:---:|
| 299 | paid | paid | paid |
| 300 | paid | free | paid |
| 499 | paid | free | paid |
| 500 | free | free | paid |

## Ask, review and approve

Run `node scripts/intent.mjs "$CLI" "$demo/shop" cli`. Send one JSON object per line. Substitute each value in angle brackets with the value from the preceding response. Stop after the preview to leave the source unchanged.

```jsonl
{"op":"plan","lang":"en","text":"Reduce free shipping by 40%."}
{"op":"answer","lang":"en","ref":"<question>","answer":"only gold members"}
{"op":"authorize","ref":"<preview>","revision":"<revision>"}
{"op":"apply","grant":"<grant>"}
```

An incomplete request returns `ask`. Use `cancel` with its reference to abandon it. Check the target, guard, old and new values, tests and proof count before approval. Only the local CLI issues a grant. A grant is consumed even on a failed write. A change to the checked project invalidates approval. Preview and question references expire after 15 minutes. A grant uses the preview deadline.

Replaying a normalized operation on the same project, including a translation, can return `already_applied`. An explicit starting value may instead be stale. Give a deliberate new operation a fresh `task` string. Keep it unchanged on retry. Deduplication covers the same resolved batch. Changing batch membership, task, operation or private state changes its identity.

## Add a project or a model

Map each stable `# @id` to both languages in [intent.json](shop/intent.json) and match the actual [guard and signature](shop/rules.ahs). Use `count`, whole `TRY` or `kurus`. The current subset allows up to 32 rules, 1–16 distinct changes per request, 512 NFC characters per sentence and cutoffs from 0 to 999999999. Unknown wording, ambiguous units and fractional stored amounts stop the plan. The adapter preserves existing comparisons over integers. It cannot invent new groups or general functions.

```bash
node scripts/intent.mjs "$CLI" train >"$demo/model.json"
node scripts/intent.mjs "$CLI" "$demo/shop" cli "$demo/model.json" <<'JSON'
{"op":"plan","lang":"en","mode":"hybrid","text":"Set the capacity at 90."}
{"op":"plan","lang":"tr","mode":"hybrid","text":"Kapasite sınırını 90 olarak belirle."}
JSON
```

`rule` uses the [base grammar](grammar.txt). `hybrid` asks the model to review only [additional forms](alternate.txt). `model` requires review on every supported change. The two classifiers must agree with the parsed action and the target, condition and numeric slots at confidence 0.65 or higher. These are bounded templates. Training uses no private project text.

| Request | Purpose |
|---|---|
| `{"op":"rank","text":"free shipping"}` | Up to three candidates. Ranking grants no write permission. |
| `{"op":"infer","candidates":[[">",300],[">=",300]],"examples":[]}` | Ask what happens at 300. Add `[300,true]` to the examples to resolve it. |
| `{"op":"context"}` | Return facts and a baseline. Pass `baseline` next time to receive changes and removals. |
| `{"op":"impact","from":"PARENT","to":"SHIP"}` | Shortest caller path when both IDs exist. Unknown calls and cycles are separate. |
| `{"op":"compare","left":"<ref>","right":"<ref>"}` | Compare plans. A shared caller may signal a conflict. |
| `{"op":"recover"}` | Local CLI only. Inspect the interrupted transaction before retrying. |

Set `lang` to `en` (default) or `tr` on each request. Protocol keys and codes are stable. Add `budget` to a preview or context request for an o200k response budget. If the complete response exceeds it, `E_BUDGET` lists the omitted fields, required total and extra tokens. The diagnostic itself can exceed a tiny budget. `compact:true` shortens caught errors outside MCP.

If a single edit would change a caller, `suggest:true` asks for a checked intermediate cutoff. The reply still stops with `E_PRESERVE` and a witness. A suggestion can be null and has no approval reference. Review it and submit a new request to proceed.

Replace `cli` with `editor` for JSON lines or `mcp` for the stdio tool `ahsare_intent`. Both require a grant for apply. Keep grants and private state outside source control. The default `~/.ahsare/intent` can contain pending text, plans and journal snapshots after interruption. Expiration does not erase files. Use this adapter only with trusted local clients. Locks coordinate participating writers. Recovery restores exact postimages and stops on unexpected contents. These checks do not guarantee isolation against external processes or durability through power loss.

Add `"format":"table"` to a plan to share column names across edits. The input array and two bit strings preserve every boundary observation. A budget applies to the formatted reply. See the [offline demo](../../../docs/EDITS_PREVIEW.md).
