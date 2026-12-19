# Ahsare 0.4, thirteenth round: tool scripts, or one program in place of a hundred tool calls

> **Türkçe özet:** Bu tur yapay zekânın program yazmasıyla değil, iş yapmasıyla ilgili.
> - **Önce ölçüm.** Yapay zekânın kendi yazdığı programlarda Ahsare Python'dan kısa çıkmıyor (9 işte Python'un 0,89 ile 1,17 katı token). README'deki "yüzde 31 daha az token" elle yazılmış küçük örnekler için doğru, modelin yazdığı programlar için değil. Onarım işlerinde Python'un yarı adımda bitirmesi de dilden değil: iki tarafta da hatalar okuyarak bulunuyor, Python tarafı bütün düzeltmeleri tek komutla uyguluyor. Yani tek başına program yazmada dilin kapatacağı büyük bir açık yok.
> - **Tokenın gittiği yer.** Bir yapay zekâ iş yaparken araç çağırır (müşteri listesi, sipariş, kayıt kapatma). Her çağrı bir gidiş geliştir ve sonucu olduğu gibi modelin önüne düşer. Yüz çağrı gereken işte yüz gidiş geliş olur.
> - **Özellik.** Betik artık araçları işlev gibi çağırıyor: `tool("sunucu.araç", {"anahtar": değer})`. Döngü, süzme ve toplama betiğin içinde yapılıyor, modele yalnızca betiğin yazdırdığı dönüyor. `ahsare mcp --tools dosya.json` komutu, bir yapay zekâ istemcisine (Claude Code, Cursor) bağlı bütün araç sunucularının önüne geçip onların yerine iki araç gösteriyor: araçları listeleyen ve betik çalıştıran.
> - **Ölçülen kazanç.** Uydurma bir arka ofiste (14 araç), aynı modelle, 22 oturum, hepsi doğru sonuç verdi. 203 araç çağrısı gereken işte tek tek çağırmak 205 adım, 178 saniye ve boş oturumun üstüne 73.000 token tuttu; Ahsare betiğiyle 6 adım, 22 saniye, 7.800 token. Küçük üç işte (9 ile 52 çağrı) token yarıya ile üçte bire indi.
> - **Python'a karşı.** Aynı araçları çağıran bir Python betiği aynı kazancı sağlıyor. Token ve adımda Ahsare Python ile aynı düzeyde, küçük işlerde 1.000 ile 2.000 token geride. Burada Python'a fark atılmadı.
> - **Python'da olmayan.** Güvenlik dilin içinde: betiğin dosyası, ağı ve başlatabileceği süreç yok, dışarıya tek kapısı `tool`. Yazılı araç ve parametre adları betik çalışmadan önce araçlarla karşılaştırılıyor. Bir şeyi değiştiren araç ilk çalıştırmada yalnızca planlanıyor; ikinci çalıştırma onaylanan listeyi harfi harfine uyguluyor ve listeden sapan ilk çağrıda duruyor. Çağrı sayısı, süre ve çıktı boyu sınırlı. Bunun için kap (container) gerekmiyor, tek dosyalık `ahsare` yetiyor.
> - **Fikir yeni değil.** Modelin araçlarını kodla çağırması Cloudflare (JavaScript) ve Anthropic (Python) tarafından duyuruldu. Yeni olan, güvenlik sınırlarının dilin kendisinde olması.
> - **Yanında gelen iki düzeltme.** Deneme oturumlarının altısından beşi `page = 1` satırında takıldı, çünkü `page` ayrılmış bir sözcüktü. Artık `page`, `view`, `route` ve `model` bildirim başı dışında sıradan ad. Bir de `[.. for k, v in sözlük]` artık çalışıyor.
> - **Eksik kalan.** Yalnız komutla başlatılan (stdio) sunucular destekleniyor, ağ üzerinden bağlananlar değil. Betiğin kullandığı bellek sınırlı değil. Geçit her betik için ayrı süreç başlatıyor. Deneme tek modelle ve uydurma veriyle yapıldı.

Not released yet: in `main` after 0.4.0-alpha.8.

## What was measured first

The round started from a question, not from a feature: where does Ahsare stand against Python on what a model pays for (tokens, steps) when it writes and repairs programs?

**Source tokens of programs a model wrote.** The token benchmark in this repository compares hand-written, idiomatic solutions of 28 small tasks, and there Ahsare needs 0.69 of Python's tokens. The earlier agent trials left programs that models wrote for the same task in both languages, from the one-page reference. Counted with `o200k_base`, comment lines dropped:

| Task set | Python | Ahsare, newest build | Ahsare, build before |
| :--- | ---: | ---: | ---: |
| Three hard tasks (depot, calc, rooms; eleventh round) | 4913 | 5179 (1.05x) | 4359 (0.89x) |
| Six tasks (fifth round) | 3239 | 3415 (1.05x) | 3800 (1.17x) |

A model writes Python in Ahsare: the same loops and the same names. The short forms that make the hand-written programs short are rarely chosen. So 0.69 is a property of the language's idiom, and what a model writes from one page is about as long as its Python.

**What a session costs.** Every Ahsare session carries the reference (3,090 tokens). In the eleventh round's trial, Python sessions used about 18,500 tokens above an empty session and Ahsare sessions 24,000 to 27,000.

**Why repair took Ahsare twice the steps.** Four sessions repeated two repair tasks of the eleventh round and listed every step with its reason. In both languages the faults were found by reading the program beside the task text. The Python sessions then applied every fix in one step (a script that rewrites the file, then the cases): 5 and 6 steps. The Ahsare sessions made one edit per fault, kept a backup and ran more edge inputs: 10 and 14 steps. The gap is how edits were applied under that trial's rules, not difficulty with the language.

The conclusion that shaped the round: for a self-contained program, the language is not what limits a current model, and its source is five to ten percent of what the session costs. The tokens go elsewhere.

## Where the tokens go

A model that does work through tools (an MCP client with servers attached) pays for a tool call twice. The call is a round trip of its own, and the whole result enters the model's context and is paid for again on every later step. A task that needs two hundred calls is two hundred round trips, whatever the model does with the results. And every tool's JSON description sits in the context from the first step on.

The known answer is to let the model write a program that makes the calls, so that only the program's output returns. Cloudflare's Code Mode does it with JavaScript in V8 isolates; Anthropic's code execution with MCP does it with Python in a sandbox. Both need a second system to make model-written code safe to run.

Ahsare already had what such a program needs from its language: capabilities a function must declare, values that cannot be printed, hard limits on loops and calls, an interpreter with two doors to the outside (the file built-ins), a start in two milliseconds, one binary. What was missing was the call itself.

## What is added

### In the language

```text
fn paid_total(customer) uses Tools:
    orders = tool("shop.list_orders", {"customer": customer, "status": "paid"})
    return [o["total"] for o in orders].sum

fn main() uses Tools:
    for c in tool("shop.list_customers", {"city": "Izmir"}):
        print(c["name"], paid_total(c["id"]))
```

- `tool(name, args)` calls a tool of the host and gives its result as Ahsare values: JSON objects are maps, arrays lists, `null` is `()`. `args` is a map; `tool(name)` passes none.
- The capability is `TOOLS` (`uses Tools`, Turkish `yetki ARAÇLAR`). Like `FS`, a function that calls `tool`, or calls a function that does, declares it; code outside functions needs nothing.
- A call that fails (the tool reports an error, a name that does not exist at run time, a bad argument) is an ordinary error: `tool(..) else fallback` or `try`. When the host stops the run (the call limit, a change that is refused or not in the approved plan, no host at all), the message starts with `Tool run stopped` and neither `else` nor `try` takes it.
- A secret cannot be an argument (checked before the run where the types show it, at the call otherwise).
- A line that is only a `tool(..)` call prints nothing, like the other effects.
- Only the interpreter runs `tool`. The JIT hands such a program back and `ahsare build` refuses it by name.
- A program that has its own function named `tool` keeps it: the built-in gives way.

The crate does not carry a call out by itself. A host installs a function with `ahsare_lang::set_tool_host`; arguments and result cross as JSON text. `ahsare_lang::set_file_access(false)` makes the file built-ins fail, and `ahsare_lang::tool_call_sites(source)` gives every `tool(..)` call of a program with its line, its name when written out and its argument keys and kinds, without running anything.

### In the command

**A tools file** is what MCP clients already read:

```json
{"mcpServers": {"shop": {"command": "ahsare", "args": ["mcp", "--demo"]}},
 "ahsare": {"max_calls": 500, "writes": "plan"}}
```

A server may carry an `ahsare` entry of its own: `allow` (name patterns a script may call), `reads` (tools that only read although the server does not say so) and `changes` (tools that change something although the server marks them as reads). Only servers started by a command (stdio) are supported.

- `ahsare tools tools.json` lists the tools the way a script calls them, one line each: `shop.list_orders {customer: String, status?: "paid"|"open"|"refunded"}  # Lists the orders of one customer.` Words after the file keep the tools that have them in name or description, and a few matches are shown in full. `ahsare tools --guide` prints one screen on writing a tool script; its program is run by the tests.
- `ahsare run --tools tools.json script.ahs` starts the servers the script names, compares every written-out call with the tools (unknown tool, unknown or missing argument, wrong kind of value: all at once, each with the closest name and the tool's signature) and only then runs. `AHSARE_TOOLS` names the file when the option is absent.
- **Changes are planned first.** A tool is a read when its server marks it `readOnlyHint` or the tools file lists it; any other tool changes something. By default a call of such a tool is written down and answers `()`. `--plan plan.json` saves the list with a hash of the script; `--apply plan.json` runs the script again and carries out the changes, each of which must equal the plan's next entry, or the run stops there. `--writes allow` makes changes at once and `--writes deny` stops at the first.
- `--sandbox` switches the file built-ins and imports off.
- `ahsare mcp --tools tools.json` is the **gateway**: an MCP server with two tools. `ahsare_tools` returns the guide and the list. `ahsare_run` takes a script, checks it, runs it in a process of its own (`--sandbox`, empty environment, time limit) and returns what it printed, cut at a size limit, with one line about the run. Planned changes come back as a numbered list with a plan id; a second call with the same code and `apply` carries them out. The servers stay up between scripts.
- `ahsare mcp --demo` is a small made-up shop server, so that all of this can be tried, and is tested, without another server.

### With an MCP client

Put the servers a model should reach into one tools file and give the client the gateway in their place:

```json
{"mcpServers": {"tools": {"command": "ahsare", "args": ["mcp", "--tools", "/path/to/tools.json"]}}}
```

The model then sees `ahsare_tools` and `ahsare_run`. The client's own question before a tool call still stands: the first `ahsare_run` of a script that changes something returns the plan, and the call that applies it names the plan's id.

### Two changes that came from watching sessions

- `page`, `view`, `route` and `model` were reserved, and `page = 1` failed with `Expected view/page title or name, found Eq`. Five of the first six Ahsare sessions of the trial wrote exactly that line (the tools return pages). These words now open a declaration only as the first word of a line with the declared name after them; everywhere else they are names. The Turkish spellings follow the same rule.
- `[.. for k, v in m]` now loops over a map's keys and values, as the `for` statement did. It was an error (`Cannot unpack a String value into 2 names`).

## What it does not change

Every program that ran before runs as before. Compared old against new with `AHSARE_PLAIN_ERRORS=1` (numbers under "Checks" below). The only programs that behave differently are ones that failed before: a program that used `page`, `view`, `route` or `model` as a name, a comprehension with two names over a map, and a call of an undefined function named `tool` (the message is another one now).

## The trial

`bench/toolscripts` holds a made-up back office as an MCP server (240 customers, 1084 orders, 368 tickets, 14 tools, results in pages of 25), four tasks with their answers, and the scripts that make the workspaces and score the sessions. Three ways to do each task, one model (the same as in the earlier rounds), a fresh session each:

- **direct**: the session calls the tools one at a time, as an MCP client lets a model do (here: one command per call, no scripts, no pipes; several calls may be sent in one step);
- **Python**: the session writes a Python script that calls the tools as functions of a module and reads only what the script prints;
- **Ahsare**: the session writes an Ahsare tool script from the guide (about 800 tokens) and the tool list, and for the task that changes something, plans and then applies.

All 22 sessions gave the right answer, and the three ways made the same five changes in the task that closes tickets. Tokens are the session's total; an empty session is 141,846, and "above empty" subtracts that.

| Task (tool calls it needs) | Way | Agent steps | Seconds | Tokens above empty |
| :--- | :--- | ---: | ---: | ---: |
| quarter (203) | direct | 205 | 178 | 73,222 |
| | Python | 4 | 21 | 7,892 |
| | Ahsare | 6 | 22 | 7,809 |
| kitchen (52) | direct | 54 | 54 | 25,159 |
| | Python, 2 sessions | 4, 4 | 20, 19 | 6,450, 6,323 |
| | Ahsare, 3 sessions | 7, 6, 6 | 23, 22, 20 | 8,120, 8,326, 7,661 |
| top (27) | direct | 29 | 40 | 16,763 |
| | Python, 2 sessions | 4, 5 | 18, 17 | 6,079, 6,140 |
| | Ahsare, 3 sessions | 7, 8, 7 | 20, 26, 24 | 7,806, 8,259, 7,988 |
| close (9 by the shortest route, 5 changes) | direct | 11 | 22 | 15,158 |
| | Python, 2 sessions | 4, 5 | 19, 22 | 6,705, 9,014 |
| | Ahsare, 3 sessions | 9, 6, 8 | 33, 27, 34 | 8,615, 7,716, 8,548 |

The third Ahsare session of each small task ran after the two language changes above; the first two ran before them.

What the numbers say:

- Against direct calls the saving grows with the work: a third to a half of the tokens on the small tasks, a ninth on the large one, and 205 steps became 6. A script's cost does not depend on how many calls it makes; a direct session's does.
- Against Python scripts there is no saving. The two are level on the large task; on the small ones Ahsare is 1,000 to 2,000 tokens and one to three steps behind. About 800 tokens of that is the guide, which a Python session does not need; the rest is an extra run or two (a reserved word before the fix, and the plan-then-apply pair, which is a step Python does not take because it makes changes at once).
- The token figure understates the direct way: it is what the session held at its end, and a client pays for the held context again on every step. That was not measured here.
- One model, one made-up system, one to three sessions per cell: the size of the effect is clear, the second digit is not.

What Ahsare has that the Python way does not is not in this table: the script cannot open a file, a socket or a process; a wrong tool or argument name stops it before the first call; changes wait for an approval that fixes them exactly; and nothing but the `ahsare` binary is needed to run model-written code this way.

## Checks

Old build (`main` before this round) against new, same machine, `AHSARE_PLAIN_ERRORS=1`, stdout, stderr and exit status compared:

| Programs | Count | Different |
| :--- | ---: | ---: |
| Every `.ahs` file of the repository | 81 | 0 |
| Random programs | 2000 | 1 (two out-of-memory messages that name another byte count) |
| Edge programs of the ninth round | 3708 | 0 (5 run out of time on both) |
| Programs at the nesting, call and loop limits | 14,928 | 0 |
| Programs that use `page`, `view`, `route`, `model` and their Turkish spellings as names in every statement position, and declare with them in every form | 6975 | 0 of the 1165 the old build treated the same way; the other 5810 were refused by the old build with one of its parse errors and are now read as names |

Instructions executed by the eleven loop programs (`valgrind --tool=callgrind`): new over old is 1.0000 on every one (the largest difference is 26,000 of 948 million). The interpreter's loop is untouched: `tool` is one more name among the built-ins the interpreter answers itself.

Tests: 291 in the language crate (11 new), 7 new command-line tests that drive `ahsare run --tools`, `ahsare tools` and the gateway against `ahsare mcp --demo`, the browser build's 153 checks. The browser build has the `tool` built-in and no host for it, so a call there stops with the message that names `ahsare run --tools`.

The trial's files are described in `bench/toolscripts/README.md`.

## Not done

- Servers reached over HTTP; only stdio.
- A memory limit for a script (the gateway survives a script that exhausts memory, the script does not).
- Running a script inside the gateway's own process: each `ahsare_run` starts a process, which costs a few milliseconds and keeps a hung script from taking the gateway down.
- The result of a planned change is `()`, so a script that needs what a change returns (a new id) cannot be planned in one piece.
- Result shapes: a tool rarely declares what it returns, so the list shows a result only when the server gives an output schema; otherwise the description has to say it.
- `tool` in built programs and in the browser build (the browser has no host to install).
- A trial with other models, with real servers, and with tasks where a script's first version is wrong in ways only data shows.
