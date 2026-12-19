# Ahsare 0.4, sixteenth round: read-ahead, or a plain loop whose tool calls do not wait for each other

> **Türkçe özet:** Bu tur, başka dillerin ve yapay zekâ araçlarının neler yaptığına bakıp Ahsare'ye alınacak olanı seçmekle başladı.
> - **Okunanlar.** Yapay zekâ için çıktığını söyleyen diller (Vera, Zero, Mog, NanoLang, ilo, MoonBit), yerleşik dillerdeki fikirler (Unison, Gleam, Roc, Pkl, Koka, Flix, Bend) ve yapay zekâ kod araçları (Aider, Serena, dil sunucularının MCP araçları, Pydantic Monty, Anthropic ve Cloudflare'in kodla araç çağırma yazıları, yeni bir dili modelin ne kadar iyi yazdığını ölçen makaleler).
> - **Çıkan sonuç.** Modelin tanımadığı bir dilde maliyet programın uzunluğunda değil, hata düzeltme turlarında ve beklemede. Kısa sözdizimi kazandırmıyor; hızlı ve kesin geri bildirim kazandırıyor.
> - **Yapılan.** Bir yapay zekâ betiği çoğu zaman şunu yazar: bir liste al, her elemanı için bir araç çağır. Bu çağrılar birbirini beklemek zorunda değil, ama düz bir döngüde bekler. Ahsare artık döngü başlarken yapacağı okumaları önceden görüp sekizini birden yola çıkarıyor. Betiğe tek sözcük eklenmiyor: aynı `for` döngüsü, aynı çıktı.
> - **Ölçülen kazanç.** On üçüncü turda modellerin yazdığı on betik (bu özellik yokken yazıldılar), her çağrının 100 ms sürdüğü sunucuda: 203 çağrılık iş 20,5 saniyeden 3,4 saniyeye, on betiğin toplamı 50,9 saniyeden 11,1 saniyeye indi. Aynı işler için modellerin yazdığı Python betikleri çağrıları tek tek yapıyor: 203 çağrılık iş 22,8 saniye. Resmî MCP örnek sunucusunda birer saniyelik on iki işlem 12,0 saniyeden 2,0 saniyeye indi.
> - **Neden sonuç değişmez.** Önden istenen bir cevap, aracın adı ve tam aynı parametrelerle saklanır ve yalnız o adı ve o parametreleri taşıyan çağrıya verilir. Tahmin yanlışsa bir okuma boşa gider, program başka bir şey görmez. Bir şeyi değiştiren araç gerçekten çalıştığında bekleyen bütün cevaplar atılır. Yalnız sunucunun "salt okur" dediği (ya da araç dosyasının öyle saydığı) araçlar önden istenir.
> - **Python'da neden yok.** Python betiği de bunu yapabilir, ama modelin iş parçacığı ya da `asyncio` kodu yazması gerekir; denemedeki yedi Python betiğinin hiçbiri yazmadı. Ahsare'de dilin kendisi yapıyor, çünkü betiğin dışarıya tek kapısı `tool` ve hangi aracın okuma olduğu biliniyor.
> - **Cevaba bağlı okumalar.** Önce kaydı alıp içindeki müşteri numarasıyla müşteriyi alan döngüde ikinci okuma, birincinin cevabı gelir gelmez yola çıkıyor (ikinci adımda eklendi).
> - **Eksik kalan.** Bir cevaba bağlı okuma yalnız bir adım izleniyor (cevabın cevabı değil). `while` ile sayfa sayfa okumada yalnız sayfa numarası birer artıyorsa sonraki sayfalar tahmin ediliyor.

Not released yet: in `main` after 0.4.0-alpha.8.

## What was read first

The round was asked to look at what recent languages and tools for machine-written code do, from their own pages, and to build what would move Ahsare ahead. Two surveys were made (the pages are listed at the end).

**Languages that say they are for models.** Vera (no variable names, mandatory contracts, error codes with a fix and a spec reference), Vercel's Zero (guidance shipped in the binary, `fix --plan`), Mog (capabilities a host grants, CPU limits), NanoLang (a test block per function; its author's lesson was that a searchable folder of examples helped a model where a reference page did not), ilo and Magpie (terse prefix or SSA syntax), MoonBit (a sampler that checks tokens against syntax and types while the model writes). Established languages: Unison and MoonBit expectations that the tool fills in, Gleam's pipelines and exhaustive `case`, Roc's `expect` and `dbg`, Pkl and CUE constraints inside types, Koka handlers, Flix queries, Bend's parallelism without syntax.

**Tools.** Edit formats (Aider, hashline), symbol tools (Serena, the MCP servers that Go, Dart, Svelte and Next.js ship), machine-applicable fixes (`cargo fix`), quiet test reporters, Pydantic's Monty (a small Python for model-written code with pause and resume at external calls), Anthropic's programmatic tool calling, Cloudflare's Code Mode, and papers on how models do in languages they were not trained on.

**What the evidence says.** For a language a model does not know, cost is not in the size of the program. A study of about 2,000 agent sessions found Python cheapest for every model and OCaml 1.3 to 1.7 times dearer, because of error-recovery loops and not because of file size. A study of a new language (Cangjie) found that execution feedback and documentation search were each worth about 20 points of success, and examples in the prompt almost nothing. Terse syntax does not pay: common words are one token each, and glyphs split into several. This matches what the thirteenth round measured here (programs a model writes in Ahsare are 0.89 to 1.17 times the size of its Python).

So the round did not change syntax. It looked for something a language can do for an agent's script that a general-purpose language cannot do without the model writing more code, and that shows up on a clock.

## The idea

A tool script fetches a list and then asks a tool once per element. Every script a model wrote in the thirteenth round's trial has this shape somewhere:

```ahsare
for o in orders:
    full = tool("desk.get_order", {"id": o["id"]})
    for i in full["items"]:
        if kitchen.contains(i["product_id"]):
            qty[i["product_id"]] = (qty[i["product_id"]] else 0) + i["quantity"]
```

Two hundred orders are two hundred calls, each waiting for the one before, though all two hundred are known the moment the loop starts. A program in a general-purpose language gets them to overlap only if its author writes threads or `async` code, which costs tokens and is easy to get wrong; none of the seven Python scripts of that trial did.

The idea of doing it for the programmer is old. Haxl (Marlow and others, "There is no Fork", 2014) batches and overlaps data fetches that are independent, with no word about concurrency in the program; GraphQL's DataLoader collects the loads of one tick into one batch; Bend runs independent calls in parallel without syntax. Those need a pure language or a special style of code. Ahsare has neither, but a tool script has two properties that are enough: `tool` is its only way out, and the host knows which tools only read. No code was taken from any of these projects.

## What is added

**Nothing to write.** The loop above runs as it is. With a tools file, `ahsare run --tools` and the gateway `ahsare mcp --tools` ask for up to eight of a loop's reads at a time.

**How.** When a run has a tool host that asks for it, the parser adds one hidden call in front of a loop: "this loop is about to call `desk.get_order` with `{"id": <element>["id"]}` for each element of `orders`". The host keeps that list. When the loop makes the first of those calls, the host sends it together with the next seven, and each time the loop takes an answer, the next announced call is sent. The loop itself is not changed: it makes its calls one after another and finds most answers waiting.

What the pass follows in a loop body, all from the text of the program:

- arguments made of the loop's element (`o["id"]`, `"C{i}"`, `i + 1`), of names set before the loop, and of written-out values, in maps and lists;
- names set on the way (`cid = c["id"]`), and a name's first value when it changes later (`page = 1` before a `while` that pages);
- the program's own functions, three calls deep (`for c in cs: total += paid_total(c["id"])`);
- conditions on the way to the call: `if`, `else`, `if ..: continue`, and a comprehension's own `if`. A condition made of the element and of names set before the loop is asked in front of the loop for every element, so a loop that calls the tool for one element in ten announces only those. A condition the pass cannot ask ahead (it calls a function of the program, or reads a name the loop changes) is left out, which only widens the guess;
- `for x in list`, `for i in a..b`, `for k, v in map`, comprehensions, loops inside loops (the inner loop announces each time it starts);
- a read that follows from another read's answer for the same element (`t = tool("desk.get_ticket", {"id": x["id"]})`, then `tool("desk.get_customer", {"id": t["customer_id"]})`). The second call is announced together with the first, with the value from the answer left open, and the host sends it as soon as the first answer is in, while the loop is still busy with earlier elements. This is followed one step deep, for whole values of the answer, and only when both calls stand at the same place in the body, so that the loop reaches both or neither.

**Pages.** A `while` loop that asks for page 1, then page 2, cannot be announced, because each call follows from the answer before. The host notices two reads in a row that differ by one in one whole number and nothing else, and guesses the next pages: one ahead at first, then two, then at most half the window. The guesses after the last page are wasted reads (three at most).

**Limits and switches.** `"ahsare": {"parallel": 8}` in the tools file sets how many reads may be on their way (default 8, at most 32; `1` switches read-ahead off); a server's own entry can lower it for that server. `AHSARE_TOOLS_PARALLEL=1` switches it off for one run. At most 4096 calls are announced per loop. Reads sent ahead count against `max_calls` while they are out. The run's last line says what happened: `tools: 203 tool calls, up to 8 reads at a time, 3 more read ahead and not used, 3.4 s`.

**Trying it.** The demo server takes a delay and writes a log: `ahsare mcp --demo --delay-ms 100 --log calls.log`.

## Why a program sees what it would have seen

- **Only reads.** A call is sent ahead only if its tool is a read: the server marks it (`readOnlyHint`) or the tools file lists it under `reads`. Everything else goes out when the program makes the call and not before.
- **An answer goes to the call that asked for exactly it.** The host files an answer under the tool's name and the canonical JSON of the arguments, and gives it out once, to a call with that name and those arguments. A wrong guess (a name changed, a branch not taken) is a read nobody takes. It cannot reach a different call.
- **A change empties the shelf.** When a tool that changes something is carried out, every answer that waits and every announced call is thrown away, so a read after a change is made after the change. A change that is only planned changes nothing, and reading ahead goes on.
- **The hidden call cannot fail.** It evaluates only names that are certainly set and written-out values; indexes and keys are looked up by the built-in, which skips an element in silence. Conditions are the program's own expressions and may fail (a missing key): they sit in a guard that takes the errors `a else b` takes, is not reported by `--caught`, and leaves the loop without a guess. If the checker refuses a program because of a hidden call, the program is parsed again without the pass. The hidden statements carry no source line, so an error report shows the same names as before.
- **Errors come at the same place.** A failed read that was sent ahead is kept as its error and raised when the loop reaches that call. A server that stops answering stops the run at the call that waits for it, as before.

What does differ: a read may reach the server earlier than the program reaches it, in another order than the program's, and up to seven reads (three for pages) may reach it that the program never uses, for instance after a `break`. A loop that changes something on every pass loses its first window of reads to the first change; the host then stops reading ahead for that tool for the rest of the run. A server that counts or bills reads sees those. A tool that is marked as a read but changes something (a "read" that marks a message as seen) must be listed under `changes` in the tools file, as it already had to be for plan runs.

## Measurements

**Scripts models wrote before the feature existed.** The thirteenth round's trial left ten Ahsare scripts and seven Python scripts that models wrote for four tasks against the benchmark server (`bench/toolscripts`). The server got a switch, `DESK_DELAY_MS`, that makes each call take that long and answers calls side by side, as a server in front of a web API does. With 100 ms per call, median of three runs, seconds (calls the server got):

| Task | Python scripts | Ahsare, one call at a time | Ahsare, read-ahead |
| :--- | :--- | :--- | :--- |
| quarter | 22.82 (225) | 20.54 (203) | 3.40 (206) |
| kitchen | 5.71 (56), 5.61 (55) | 5.29 (52), 5.30 (52), 5.29 (52) | 1.15 (53), 1.15 (53), 1.05 (53) |
| top | 4.01 (39), 2.78 (27) | 2.87 (28), 1.04 (10), 1.04 (10) | 0.54 (28), 0.44 (13), 0.44 (13) |
| close | 1.77 (17), 0.56 (5) | 1.45 (14), 2.56 (25), 5.49 (54) | 0.84 (16), 0.64 (26), 1.45 (56) |

All ten scripts print the same with and without read-ahead. Their sum goes from 50.9 s to 11.1 s (4.6 times); the least gain is 1.7 times. The third `close` script asks for a ticket and then for the customer named in the ticket's answer; before reads that follow from an answer were added it took 3.07 s. The Python scripts make their calls one at a time, like Ahsare without read-ahead; a model could write concurrent Python, and none did. The numbers are for this server and this delay: with calls that take a millisecond there is nothing to gain, and a server that answers one call at a time gains nothing either.

**A real server.** The MCP project's own reference server (`@modelcontextprotocol/server-everything`, built on the official TypeScript SDK) has a tool that takes a given number of seconds. Twelve calls of one second in a plain `for` loop: 12.0 s one at a time, 2.0 s with read-ahead. Sixty file reads through the reference filesystem server: the same output both ways, no gain (each read takes well under a millisecond).

**The gateway.** The same loop through `ahsare mcp --tools` (script in a process of its own): 25 calls of 100 ms, 2.5 s to 0.5 s.

## Checks

- Language crate: 311 tests (13 new in `v16_tests.rs`), with the native tests on. Command: 7 new tests in `tests/read_ahead_cli.rs` against the demo server with a delay and a log (several calls in the works at once, same output and same plan as one call at a time, a change throws away what was read before it, the call limit, a loop that ends early, the gateway), and one for page guessing.
- 300 random tool scripts (loops, conditions, helper functions, early ends, failing calls, changes between reads) run one call at a time and with read-ahead, changes carried out, and 120 of them again against a server with a delay: output, error report, exit status and call count the same in all; every call the serial run made was made. A second set of 300 with reads that follow from answers, 150 of them again with a delay: the same. The generator found one fault on the way (an answer that arrived before the call waited for it was dropped), fixed.
- Programs without tools do not take the new path (the pass runs only when a host asks). Old build against new, error reports in the old form: 81 repository programs, 1000 random programs and 3708 edge programs, 0 different. Instructions of the eleven loop programs, new over old: 1.0000 on ten and 0.9905 on the eleventh (callgrind).

## Not done

- **Longer chains.** A read that follows from an answer is followed one step; an answer of an answer is not, and neither is a value that is only part of a text (`"order-{t["id"]}"`).
- **Cursor pages.** Pages named by a token from the last answer cannot be guessed.
- **HTTP servers**, as before; and a server that answers one call at a time gains nothing.
- **A trial with models.** The scripts measured are the ones models wrote before; no new sessions were run, because the feature asks nothing of the model.
- **A memo across runs.** The gateway asks again for everything when a model runs a slightly changed script.

## Next candidates, ranked

1. Record and replay of tool calls (`run --record`, `--replay`): rework a script with no live calls, and tests with fixed answers.
2. Function values with `|>` and `_` capture, default and named arguments, `match` with a check that every case is handled: the known gaps that make a model's Python habits fail.
3. `example f(x) == ?` filled in by `ahsare test --update`, and `dbg`.
4. Fixes a tool can apply in one step (`ahsare fix`, replacement spans in `check --json`), and offline search of the reference and examples (`ahsare doc <words>`).
5. Lists of records printed as a table (header once, a row per line) where a model reads tool results.
6. Pause and resume of a script at a tool call (a change waits for a person, the script goes on later).

## Sources

Languages: Vera (github.com/aallan/vera), Zero (github.com/vercel-labs/zero), Mog (github.com/voltropy/mog), NanoLang (github.com/jordanhubbard/nanolang, simonwillison.net/2026/Jan/19/nanolang), ilo (danieljohnmorris.com/projects/ilo-lang), MoonBit (moonbitlang.com/blog/moonbit-ai, docs.moonbitlang.com), Unison (unison-lang.org/docs/usage-topics/testing), Gleam (tour.gleam.run), Roc, Pkl (pkl-lang.org/blog/using-types.html), CUE, BAML (boundaryml.com/blog/schema-aligned-parsing), Koka, Flix, Marimo, Bend (github.com/HigherOrderCO/Bend), Hylo, Darklang, TOON (and arxiv.org/abs/2603.03306 on models writing it).

Tools and studies: Aider (aider.chat/docs/unified-diffs.html, repomap.html), hashline (stencil.so/blog/the-harness-problem), Serena (github.com/oraios/serena), rustc JSON diagnostics (doc.rust-lang.org/rustc/json.html), gopls, Dart, Svelte and Next.js MCP servers, Vitest reporters, Pydantic Monty (github.com/pydantic/monty), Anthropic advanced tool use (anthropic.com/engineering/advanced-tool-use), Cloudflare Code Mode (blog.cloudflare.com/code-mode-mcp), arxiv.org/abs/2607.22807 (cost of agents per language), arxiv.org/abs/2602.06976 (Cangjie), arxiv.org/abs/2603.09678 (EsoLang-Bench), arxiv.org/abs/2504.09246 (type-constrained decoding).

For this round's feature: Haxl (simonmar.github.io/bib/nofork-2014_abstract.html) and DataLoader (github.com/graphql/dataloader) as prior art for fetching ahead without the programmer asking; the page guess is the stride prefetcher of processors applied to tool calls.
