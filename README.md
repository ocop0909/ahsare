<p align="center">
  <img src="docs/assets/banner.svg" alt="Ahsare 0.4.0-alpha.14 — experimental language core and 1.58-bit AI toolkit" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml"><img src="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/Core-9%20Crates%20%7C%20alpha-orange.svg" alt="Rust workspace: 9 crates, alpha"></a>
  <a href="https://github.com/ocop0909/ahsare/releases/latest"><img src="https://img.shields.io/github/v/release/ocop0909/ahsare?color=38bdf8" alt="Latest Release"></a>
</p>

**[Verified edits preview · Doğrulanmış düzenlemeler](docs/EDITS_PREVIEW.md)**

Run `node demo.mjs en` in the [preview kit](https://github.com/ocop0909/ahsare/releases/tag/edits-preview-1). Compare six individual edits with a single reviewed batch, then try a forbidden change. Works offline with Node.js 20+.

[Ön sürüm paketinde](https://github.com/ocop0909/ahsare/releases/tag/edits-preview-1) `node demo.mjs tr` çalıştırın. Altı ayrı işlemi tek onaylı toplu değişiklikle karşılaştırın ve yasaklı işlemi sınayın. Node.js 20+ ile çevrimdışı çalışır.

[Teach Rescue / Rescue'a öğret](docs/RESCUE.md) · [93 new bugs / 93 yeni hata](bench/learn/README.md) · [Cases / Görevler](bench/learn/CASES.md)

Rescue can learn from a verified edit, a checked agent reply or a trusted Git history. Try `python3 scripts/learn_demo.py` after setup. It learned 19 rules from 20 prior fixes. One transferred from SemVer to Jinja and reproduced the upstream file exactly. Both offline policies solved **1/93**. The success rate did not increase.

Rescue doğrulanmış bir düzenlemeden, sınanmış ajan yanıtından veya güvenilen Git geçmişinden öğrenebiliyor. Kurulumdan sonra `python3 scripts/learn_demo.py --lang tr` ile deneyin. Önceki 20 düzeltmeden 19 kural çıkardı. SemVer'den Jinja'ya aktardığı bir kural özgün dosyayı birebir üretti. İki yerel yöntemin de sonucu **1/93**. Başarı oranı artmadı.

[Rescue](docs/RESCUE.md) · [100 historical bugs](bench/hundred/README.md#english) · [100 gerçek hata](bench/hundred/README.md#türkçe) · [Cases / Görevler](bench/hundred/CASES.md)

On 100 historical Python regressions from seven projects, Field Preview 4 passed **4/100** with 49,796 model tokens. Rescue with a single optional model call passed **5/100** with 37,353 tokens (25.0% fewer). The extra review supported 2 and 4 respectively. Try the local tool with `python3 scripts/rescue.py --demo` after setup.

Yedi Python projesindeki 100 gerçek hatada Field Preview 4 **4/100** başarı ve 49.796 model tokenı kaydetti. En fazla bir model çağrısı kullanan Rescue **5/100** başarı sağladı ve 37.353 token kullandı (%25,0 daha az). Ek denetim sırasıyla 2 ve 4 sonucu destekledi. Kurulumdan sonra yerel aracı `python3 scripts/rescue.py --demo --lang tr` ile deneyin.

[30 bugs with hidden targets](bench/wild/README.md#english) · [Hedefi gizlenen 30 hata](bench/wild/README.md#türkçe) · [Cases / Görevler](bench/wild/CASES.md)

Given a failing test, Ahsare picked the right file first on 11 of 30 historical bugs across five new Python projects. Both initial budgets solved zero. On the same cases after revision, it located 21 files and passed five repairs using local rules. Model tokens fell from 26,011 (wide) and 13,199 (lean) to 12,537.

Başarısız test verildiğinde Ahsare beş yeni Python projesindeki 30 gerçek hatanın 11’inde doğru dosyayı ilk sırada buldu. İlk iki yöntem de sıfır onarım yaptı. Aynı görevlerde güncellenen yöntem 21 dosyayı buldu ve yerel kurallarla beş hatayı düzeltti. Geniş yöntem 26.011, dar yöntem 13.199, güncel yöntem 12.537 model tokenı kullandı.

[Six open reports across four projects](bench/transfer/README.md#english) · [Dört projeden altı açık hata](bench/transfer/README.md#türkçe) · [Tool / Araç](docs/GUARDED_EDITS.md)

In six assisted Python repairs, guarded Ahsare edits passed **1/6** with **7,333 model tokens**. The earlier compact procedure passed 0/6 with 9,166 tokens and full functions passed 0/6 with 10,642. Guarded edits used 20.0% fewer model tokens than compact and 31.1% fewer than full functions, counting failed calls. We supplied the target function. The sample is too small to estimate general savings. In a separate retest, rules written after seeing these tasks passed 4/6 without model calls.

Altı Python hatasında denetimli Ahsare düzenlemeleri **7.333 model tokenıyla 1/6** başarı sağladı. Eski kısa yöntem 9.166 tokenla 0/6, tam işlevler 10.642 tokenla 0/6 yaptı. Başarısız çağrılar dahil denetimli yöntem kısa yönteme göre %20,0, tam işlevlere göre %31,1 daha az model tokenı kullandı. Hedef işlevi önceden verdik. Örneklem genel tasarrufu tahmin etmek için küçük. Bu görevleri gördükten sonra yazdığımız kurallar ayrı bir tekrarda model çağırmadan 4/6 yaptı.

[Four open Humanize reports](bench/live/README.md) · [Dört açık Humanize hatası](bench/live/README_TR.md)

Qwen2.5-Coder-7B passed 1/4 tasks with full functions and 0/4 with Ahsare’s compact view. The compact arm used 11,703 model tokens versus 15,014 including retries. The lower count came with fewer successful repairs. Separately, Ahsare’s updated `edit --pack` applied four Codex-written fixes. With new regression tests, 913 tests passed and two were skipped.

Qwen2.5-Coder-7B tam fonksiyonlarla 4 görevden 1’ini geçti. Ahsare’nin kısa görünümüyle 4 görevden hiçbiri geçmedi. Tekrarlar dahil tam görünüm 15.014, kısa görünüm 11.703 token kullandı. Daha düşük token tüketimiyle birlikte başarı da düştü. Ayrı çalışmada güncellenen `edit --pack` ile Codex’in yazdığı dört düzeltme uygulandı. Yeni testlerle 913 test geçti, ikisi atlandı.

[Repair from a failing test](bench/blind/README.md) · [Başarısız testten onarıma](bench/blind/README_TR.md)

[2026 results](bench/blind/HOLDOUT.md) · With the solver frozen, 15 of 27 later tasks qualified. One patch matched the upstream file on the first attempt. Two more passed the suites and agreed with upstream on 135,726 additional calls combined. All three involve newlines in Packaging filenames. Twelve tasks remained unsolved. No end-to-end token savings claim.

[2026 sonuçları](bench/blind/HOLDOUT.md) · Kuralları sabitledikten sonra denenen 27 görevin 15’i ölçüme uygundu. Bir yama ilk denemede özgün dosyayla birebir eşleşti. İki yama daha testlerden geçti ve toplam 135.726 ek çağrıda özgün çözümlerle aynı sonucu verdi. Üçü de Packaging’de dosya adlarındaki satır sonlarıyla ilgili. 12 görev çözülemedi. Toplam token kazancı kanıtlanmadı.

In the initial experiment, given a repository and a reproducing test, the solver ranked the correct file first in 10 of 14 eligible cases. Follow-up rules reproduced two selected repairs without a model. Four eligible tasks on new projects yielded zero repairs. [All 30 records and failures](bench/blind/CASES.md) include a wrong patch that passed 5,532 tests.

İlk deneyde depo ve hatayı gösteren test verildiğinde çözücü, ölçüme uygun 14 görevin 10’unda doğru dosyayı ilk sırada buldu. Ek kurallarla seçili iki onarımı model çağırmadan tekrarladı. Yeni projelerdeki dört görevde başarı sıfırdı. [30 kaydın tamamında](bench/blind/CASES.md) 5.532 testi geçen hatalı yama da gösteriliyor.

**[Historical Python patches](bench/field/README.md) · [Gerçek projelerin yamaları](bench/field/README_TR.md)**

`ahsare edit --pack` reproduced 71/71 approved changes and restored all originals with `undo`. The edit payload used 31.6% fewer o200k_base tokens than a zero-context Git diff. In the separate model trial on 17 SymPy bugs, Qwen2.5-Coder-3B solved 0/17 with Ahsare and 0/17 with BM25. Total savings per successful repair remain unknown.

`ahsare edit --pack` onaylı 71 değişikliğin tamamını üretti. `undo` ile 71 dosyanın tamamı geri alındı. Yama içeriği ek bağlamsız Git yamasına göre %31,6 daha az o200k_base token tuttu. Ayrı bir deneyde Qwen2.5-Coder-3B, 17 SymPy hatasında hem Ahsare hem de BM25 ile 0/17 yaptı. Başarılı onarım başına toplam tasarruf bilinmiyor.

<h3 align="center">File summaries on six tasks with Claude Sonnet</h3>

<p align="center">One call, <code>ahsare look</code>, tells an AI agent what it needs to know of its files. One binary with nothing else to install, which also runs the Python agents already write.</p>

```text
$ ahsare look TASK.md sales/ app.log      every row read, few lines said
sales/2025-01.csv .. 2025-12.csv: 12 files with one header, a table of 960 rows, delimiter ","
  region: 4 values: east 254, west 245, north 233, south 228
  qty: int x889 1..9; empty x48 (2025-01.csv:28, ..); text x23 "n/a" (2025-01.csv:30, ..)
  the header again x4: 2025-03.csv:43, 2025-06.csv:43, 2025-09.csv:43, 2025-12.csv:43
```

An agent begins a job on files with `ls`, `head` and a script of its own that counts keys, kinds and odd rows, and carries all of it through every later step. On six jobs the command was not made with, four times each with Claude Sonnet: **34% fewer tokens read, 25% fewer written, 18% fewer dollars, 24 of 24 answers right with it and without it**. The same advice without the command made the jobs 15% dearer. These are short jobs on files, with one model; the jobs, the checks and what the numbers do not say are in [docs/DESIGN_V100.md](docs/DESIGN_V100.md).

To tell Claude Code about it: `ahsare skill --install .claude/skills`.

**And what an agent did can be taken back.**

```text
$ ahsare guard claude                     once, in your project: from now on every command and edit
$ ahsare history                          of Claude Code is a run you can see ...
   1    3s ago  Bash: rm src/notes.txt  (1 change)
$ ahsare undo                             ... and take back, to the byte
```

Without an agent, or with another one:

```text
$ ahsare plan cleanup.py                  see it first: nothing on the disk is touched
  ~ project/conf.ini  +1 -1
  - project/photos  folder, 1 file
  - project/src  folder, 200 files
$ ahsare cleanup.py                       run it
$ ahsare undo                             and take it back, to the byte
undone 2: 3 changes
$ ahsare do git reset --hard              any other command, with the same way back
$ ahsare undo
$ ahsare why report.py                    which lines and values made this result?
```

A script's own changes are taken back wherever they were made. What other programs do (`rm`, `git`, `npm`) is taken back when they run through `ahsare do` or under `ahsare guard`, inside the project's folder. Nothing brings back what went over a network or changed in a database elsewhere ([docs/DESIGN_V68.md](docs/DESIGN_V68.md), [docs/DESIGN_V92.md](docs/DESIGN_V92.md), [docs/DESIGN_V93.md](docs/DESIGN_V93.md)).

Ahsare is also a language of its own, with static checks Python does not have, proofs of a function's contract, and one program that runs on an interpreter, a JIT and as a native binary with the same output. Its syntax is measured against the real tokenizers (`o200k_base`, `cl100k_base`): 28 programs take 31% fewer tokens than in Python. That is the size of the program text, not of an agent's whole bill: in our experiment with six jobs, three times each, the agent spent 78% more with Ahsare than with Python and got one job wrong each time ([bench/agent](bench/agent/README.md)); the fault behind the wrong job is mended in this version, the cost is what we work on now.

**In development for [0.4.0-alpha.14](docs/releases/0.4.0-alpha.14.md)**

- [Preview a change in English or Turkish](examples/ai/intent/README.md). Two ways to lower a shipping threshold produce the same checked edit. [See the 50 goals](docs/AI_INTENT.md) and [the measured limits](bench/intent/README.md).
- [Generate two-input functions and propose checked threshold changes](docs/AI_ORDER_TR.md). The order model solved 60 controlled tasks and rejected all six raw English descriptions.
- [Train a small Ahsare model to propose integer functions](examples/ai/code/README.md). Compare three candidates on examples and request another input when they disagree.
- [Adapt only the output layer](docs/AI_ADAPT_TR.md) of an Ahsare model and switch back by omitting the patch. [30 next goals](docs/AI_NEXT_TR.md) track usability, cost and transfer.
- [Build a model with the local AI package](lib/ai/README.md). Plan a training run, resume AdamW and export weights. [Scale trials](docs/AI_SCALE_TR.md) cover up to 2,383,104 parameters, optional GPU matrix products and a failed transfer test.
- [Train a two-block Transformer in Ahsare](examples/ai/README.md) from eight Turkish sentences. The example uses reverse-mode differentiation, AdamW and cached decoding. See [the experiments and limits](docs/AI_RESULTS_TR.md) and [60 goals in Turkish](docs/AI_ROADMAP_TR.md).
- [Run local checks and edits](docs/LOCAL.md) with `ahsare local`. [24 acceptance checks](docs/LOCAL_CHECKS.md) cover integer rules, combined edits and supported bilingual requests without inference.

- [Preview a Turkish or English request](docs/REQUESTS.md) with `ahsare agent understand 'reduce shipping (only premium) by 40%'`. A marked threshold can be checked without a model. [24 checks](docs/REQUEST_CHECKS.md) include 120 verified template changes and 30 clarifications. On 12 additional phrasings six needed clarification.
- In the [paired model experiment](docs/REQUEST_CHECKS.md#measured-results), replacing the four-rule list with the **complete computed suggestion** reduced prompt and reply tokens by 73.4% and 69.7% on those 150 synthetic tasks. Both small models still ignored some correct suggestions. These measurements exclude setup and local tool traffic.

- [Find a target, ask about ambiguity and preview the result](docs/INTENT.md) with `ahsare intent find shipping`, `ahsare intent solve Build 'x=3,7=>false'` and `ahsare intent shadow job.txt Build x=4`. `intent mask` constrains the response vocabulary and `intent pick` checks the resulting edit.
- [Check a task budget](docs/INTENT.md#paying-for-context-once) and refresh only changed context records with `agent sync`. The native `ahsare tokens o200k_base` counts standard input without Python. [Twenty checks](docs/INTENT_CHECKS.md) include tool traffic measurements. Qwen2.5-Coder-0.5B solved 0/30 maintenance tasks in each of five languages. A follow-up with constrained replies solved 5/30 in Ahsare, 6 in Go and Python and 7 in Rust and TypeScript. This trial showed no overall token advantage for Ahsare.
- [Compile a threshold goal](docs/GOALS.md) with `ahsare goal @id:SHIP 'total>=300' --strict --tests --diff`. Review caller failures, record decision versions and compare the old and new results. Four native agent commands run without Python.
- [A frozen set of 30 new choices](docs/GOAL_CHECKS.md) tested two Qwen2.5-Coder sizes. Restricting replies to listed regions reduced measured tokens by 43.1% and 22.6%. Correct selections rose from 12 to 20 and 14 to 19. These figures exclude finding the target and constructing the choices.
- [Test results on 30 synthetic choices](docs/AGENT_CHECKS.md#model-experiment) with a 0.5B model gave 27 correct and 4781 tokens for full commands. Adding a grammar gave 27 and 4785. An exploratory region-only prompt gave 28 and 3878. One-letter choices fell to 11 and 6307. These counts include retries.
- [Work across sessions](docs/AGENT.md) with `ahsare memory dna`, `ahsare agent handoff` and `ahsare agent resume`. Ask for a ranked interface with `ahsare agent context @id:SHIP --tokens 180`. The optional session client requires Python 3.11+ and uses the native BPE counter when Python tiktoken is absent and a token budget is requested. [Checks and model measurements](docs/AGENT_CHECKS.md) separate tool traffic from model usage.
- [Describe the return change](docs/CHANGE.md) with `ahsare change @id:SHIP 'premium=true,total=300..499=>true' --diff --save`. Inspect the proposed line, then use `ahsare change --apply REV`. The compiler verifies the exact difference for supported Boolean functions. [Checks and tool token counts](docs/CHANGE_CHECKS.md) cover single and multi-file edits.
- Leave a [project baseline](docs/PROJECT_MEMORY.md) with `ahsare memory save`. In the next session, `ahsare memory` shows changes and Ahsare callers across local imports. Mark a function with `# @id F82` and use `ahsare memory impact @id:F82` even after a rename.
- Declare [forbidden outcomes](docs/NEVER.md) in `ahsare.never`, audit with `ahsare never check` and ask `never gaps @id:SHIP` for missing decisions. [Fill a draft](docs/FILL.md) with a unique rule or use `ahsare fill @id:NEW --from @id:OLD` to preview a proven equivalent expression.
- [Infer a new Boolean rule](docs/INFER.md) from examples with `ahsare choices @id:SHIP --infer --table 'total;299=>false;300=>true'`. A remaining ambiguity yields a question.
- Leave a single `return ?` in a Boolean draft. [Ask for checked expressions](docs/CHOICES.md) with `ahsare choices @id:SHIP`. Supply examples or request a JSON Schema enum.
- [Check selected callers](docs/CALLER_CHECKS.md) with `--caller @id:REG same`. Add `--remember` to a rejected ID preview to save a counterexample. Replay it in a later session with `ahsare memory test`.
- Require an [exact return change](docs/PRESERVE.md) with `delta --preserve`. On supported Boolean rules it checks every input region and shows a counterexample when the proposed change violates the request.
- Ask for a [checked function summary](docs/FUNCTION_CONTEXT.md) with `ahsare context`. Preview a guarded threshold change with `ahsare delta`. On 16 independent queries, summary responses used 65.6–66.2% fewer tokens than `look`. They omit implementation details.
- Three [agent editing trials](docs/AGENT_EDITING.md) measured cost changes of +6.8%, −7.4% and −3.3%. In a repeat on the same six tasks with shorter instructions, both arms passed 18/18. Estimated cost fell 5.7% while total tokens rose 1.8%. Savings on unseen tasks remain unproven.
- Use `ahsare look --bytes 1024 src/ parse` to cap a response and [`ahsare cost report results.json`](bench/edit/README.md) to compare paired trials including failed attempts.

**Already available**

- **`ahsare look`**, described above.
- **`ahsare resume` never pays twice.** A mended program that first asked whether a file was there made `resume` run finished commands again. It keeps its place now, or stops and changes nothing ([docs/DESIGN_V99.md](docs/DESIGN_V99.md)).
- **What Ahsare lacks does not stop a script.** A `.py` program that uses something Ahsare has not is run by the machine's `python3`, where there is one, and a line says so; never after it changed a file or started a program. `AHSARE_PYTHON=0` turns it off ([docs/DESIGN_V98.md](docs/DESIGN_V98.md)).

From the releases before:

- **A guard for Claude Code.** `ahsare guard claude`, and what the agent does to the project's files can be taken back call by call, files only a shell command touched included ([docs/DESIGN_V93.md](docs/DESIGN_V93.md)).
- **Any command can be taken back.** `ahsare do rm -rf src`, `ahsare do git clean -fdx`, and `ahsare undo` puts the project's folder back to the byte, `.git` and work nobody committed included ([docs/DESIGN_V92.md](docs/DESIGN_V92.md)).
- **Whole numbers without a top and real `bytes`, in `.py` files.** `2**64`, `math.factorial(30)` and hashes modulo `2**61 - 1` give Python's digits; `b"..."`, `bytearray`, `encode`, files opened with `"rb"` and `hashlib` work on bytes, not on text ([docs/DESIGN_V89.md](docs/DESIGN_V89.md), [docs/DESIGN_V90.md](docs/DESIGN_V90.md)).
- **A program that can be taken back.** `ahsare plan script.py` runs a script to its end without touching a file and shows what it would create, change and remove; `ahsare apply` does exactly that. `ahsare undo` takes back what a run did to your files, a deleted folder included. `with transaction():` makes a block happen whole or not at all ([docs/DESIGN_V68.md](docs/DESIGN_V68.md)).
- **A failed script goes on from where it stopped.** Mend the line and call `ahsare resume script.py`: the clone, the build and the three-minute test run it had finished are not done again, and no line is appended twice ([docs/DESIGN_V72.md](docs/DESIGN_V72.md)).
- **A wrong result explains itself.** `ahsare why script.py` shows which lines, values and conditions made the last line of output, back to the file the data came from, with no `print` added and no file touched ([docs/DESIGN_V73.md](docs/DESIGN_V73.md)).
- **The scripts an agent writes every day run as they are.** `os`, `pathlib`, `subprocess`, `csv`, `json`, `re`, `argparse`, `datetime` and the other everyday modules are in one binary with nothing to install. `ahsare py - <<'EOF'` stands where `python3 - <<'EOF'` stood. On 55 such scripts, 54 give CPython's output byte for byte; before this round 4 did. They were written beside the library; of 487 everyday idioms taken one at a time, 444 print the same and none prints something else ([bench/idioms](bench/idioms/README.md)).
- **Machine code with nothing to install.** Loops, calls and list work run several times faster than CPython on the measured programs ([bench/loops](bench/loops/README.md)), text and map loops now too, and work that touches nothing outside itself runs on every core.
- **Proved, not only tested.** `ahsare prove` settles a function's contract lines for every input, a whole sort and a partition included, and a proved line costs nothing when the program runs.
- **A server's tools as functions.** One script replaces a long row of tool calls, with the limits in a file and changes planned before they are made.

[examples/showcase](examples/showcase/README.md) shows the last two in one folder.

The same bank account, both printing the same three lines:

**Python: 133 tokens**
```python
class Account:
    def __init__(self, owner, balance):
        self.owner = owner
        self.balance = balance

    def deposit(self, amount):
        self.balance += amount
        print(f"Deposited {amount}, balance {self.balance}")

    def withdraw(self, amount):
        if amount > self.balance:
            print(f"Insufficient funds for {amount}, balance {self.balance}")
        else:
            self.balance -= amount
            print(f"Withdrew {amount}, balance {self.balance}")


acc = Account("Ayse", 100)
acc.deposit(50)
acc.withdraw(30)
acc.withdraw(500)
```

**Ahsare: 92 tokens**
```ahsare
model Account(owner, balance):
    deposit(amount):
        balance += amount
        "Deposited {amount}, balance {balance}"

    withdraw(amount):
        if amount > balance: "Insufficient funds for {amount}, balance {balance}"
        else:
            balance -= amount
            "Withdrew {amount}, balance {balance}"

acc = Account("Ayse",100)
acc.deposit(50)
acc.withdraw(30)
acc.withdraw(500)
```

## Measured, not claimed

28 small programs solved idiomatically in each language. Every solution is executed and must print the expected output exactly, every one is formatted by its language's standard formatter, and CI checks on every push that the table is current ([bench/tokens/RESULTS.md](bench/tokens/RESULTS.md)).

| Ahsare against | Total tokens (`o200k_base`) | Ratio | Ahsare shorter in |
| :--- | ---: | ---: | ---: |
| Python | 1039 vs 1497 | **0.69x** | 28 of 28 tasks |
| JavaScript | 1039 vs 1934 | **0.54x** | 28 of 28 tasks |
| Rust | 984 vs 2070 | **0.48x** | 27 of 27 tasks |
| C | 984 vs 3376 | **0.29x** | 27 of 27 tasks |

What this measures is the language's own idiom: the solutions are written by hand in the short forms Ahsare offers. A model that writes Ahsare from a one-page reference mostly writes the same loops and names it would write in Python, and the programs models wrote in our agent trials came out about as long as their Python twins (1.05 times their tokens; [docs/DESIGN_V13.md](docs/DESIGN_V13.md)). With a short page of only the short forms its programs were 0 to 10% shorter on new tasks and more of them failed ([docs/SHORT_FORMS.md](docs/SHORT_FORMS.md)): let an agent write plain Python and run it with `ahsare`.

## Why Ahsare

- **Tokens are the new compute bill.** The syntax drops what costs tokens without carrying meaning:
  - a value on its own line prints itself;
  - a loop needs no variable name (`for xs: it * 2`);
  - a function is written like math (`square(n) = n * n`);
  - `if`/`elif` chains become case lists;
  - data is read with a dot (`rows.price.sum`).

  The canonical formatter writes `[5,2,9]` rather than `[5, 2, 9]`, because a space before a digit is a separate token in both tokenizers. This one rule is measured on its own: without it the ratio is 0.72x instead of 0.69x.
- **AI-written code needs guarantees a reviewer can trust.** These are checked before a program runs:
  - units of measure (`100.0 Meter / 8.0 Second`; adding meters to seconds is an error);
  - secrets that cannot be printed or leaked;
  - capabilities (`uses FS`).

  `ahsare check --json` gives agents machine-readable diagnostics without running the code (several independent errors at once, an id per instance, diffs between saved reports that never call an unchecked error fixed). `ahsare verify` checks a program, runs its cases each in a fresh directory and returns one JSON record whose `ok` always agrees with the exit code. `ahsare rule dedup` turns examples and a few decisions into a verified deduplication program. `ahsare mcp` serves the same check, and the build's capabilities, to MCP clients. The interpreter and checker also run in a browser as an import-free WebAssembly module (`scripts/build_web.sh`), tested offline against the desktop build.
- **`ahsare run` gets that speed by itself.** A program that runs for a while is built in the background and kept; the next `ahsare run` of the same text answers from the built program, with the same output. The first run is not slower (the interpreter starts at once and the build runs beside it), a program of a few milliseconds is never built, and an error is always the interpreter's report. Without `clang`, and for a program that cannot be built or writes files, the command is the interpreter as before ([docs/DESIGN_V14.md](docs/DESIGN_V14.md)).
- **Built programs are several times ahead of Python.** `ahsare build file.ahs` compiles a program through C to one executable that prints what `ahsare run` prints and stops at the same limits with the same message. On the eleven loop programs it is 3.6 to 83 times ahead of CPython 3.13 (the least on text and map work, the most on whole-number loops), and since this round that holds for programs with lists, texts, maps, records and `Float`s, not only whole numbers. It needs `clang` on the machine and takes about a second to build; `secret` values, `view`/`route` and the `table_*` built-ins stay with the interpreter ([docs/DESIGN_V12.md](docs/DESIGN_V12.md)).
- **An error says what to change.** An uncaught error prints the values of the failing line (`= here:`), the calls that led there with their values (`= called from line N:`) and a repair line worked out from them (`= fix:`); `ahsare check` warns about four mistakes that raise no error, and `ahsare run --caught` shows the errors a `try` took ([docs/DESIGN_V11.md](docs/DESIGN_V11.md)).
- **Written as in Python, it runs.** A model that has not read Ahsare writes `def`, `True`, `None`, `f"{x:.2f}"`, `range(n)`, `x // 2`, `sorted(xs, key=lambda p: p[1])`, default and named arguments, `match`, `assert`. Each of these was an error with a hint; each is now read as what Ahsare already has, before any engine sees the program ([docs/DESIGN_V21.md](docs/DESIGN_V21.md)). Only a program that stopped with an error is read differently, and a name a program binds stays its own. Of 110 small Python programs with one habit each, 27 printed what Python prints before and 89 do now ([bench/habits](bench/habits/README.md)). Twelve sessions that were given no reference, only "it reads like Python", solved six tasks on both builds; on the new one they took 60 tool calls where the old one took 86. In an `.ahs` file Ahsare is not Python: `7 / 2` is `3`, `-7 % 3` is `-1` and `a or b` is a Bool. A `.py` file gets Python's results, and `class`, functions as values and number keys came in later rounds (below); the reference lists what still differs.
- **Files, the command line and standard input, as a script has them.** `with open(path) as f:`, `f.read()`, `for line in f:`, `f.write(..)`, `json.load(f)`, `sys.argv`, `sys.exit(3)`, `input()`, `sys.stdin.read()`, `print(x, end="")` run as written, and `ahsare run prog.ahs one two < input.txt` gives the program its arguments and its input ([docs/DESIGN_V22.md](docs/DESIGN_V22.md)). With them came `try` .. `finally`, a map's `pop` and `setdefault`, sets, `ord` / `chr`, `%` and `.format` texts, `heapq`, `bisect` and `deque`, and a line that only calls a `def` function prints nothing, as in Python. The habit suite grew to 174 small programs: 94 printed what Python prints before, 144 do now. A run with tools or `--sandbox` gets no file, no argument and no input this way. Whole programs moved little in this step (10 of 30 that models wrote ran before, 11 after it): `class`, a nested `def` and a function as a value stopped them, and the next step took those on.
- **Classes, closures and functions as values, read as what the language has.** `class Name:` with `__init__`, methods, inheritance, `@dataclass` and `__str__`, a `def` inside a `def`, `ops[key](a, b)`, `apply(f, x)` and `lambda` anywhere run as written. None is a new kind of value: before any engine sees the program a class becomes a `model` with functions, an inner function a function that is handed what it reads, a function value its name. So the built program and the browser run them too. `if not found:` reads `()` as false. Habit programs the same as Python: 144 → 156 of 174; whole model-written Python programs unchanged: 11 → 13 of 30. In an `.ahs` file an object is still a value: two names for one object do not share changes (a `.py` file shares them since the round below) ([docs/DESIGN_V24.md](docs/DESIGN_V24.md)).
- **A `.py` file gets Python's results.** Where Python and Ahsare give another result for the same text without a word, a file named `.py` now gets Python's: `7 / 2` is `3.5`, `-7 % 3` is `2`, `name or "anon"` gives a value, quotes and escapes are Python's, braces in a plain string are text, and `print` writes `True`, `None`, `3.0` and `['a', 'b']`. `.ahs` files read as before. Habit programs the same as Python: 156 → 162 of 174 ([docs/DESIGN_V25.md](docs/DESIGN_V25.md)).
- **Several `except` lines, each for its kinds of error.** `except ValueError as e:` next to `except KeyError:`, `except (A, B):`, `except LookupError:`, the program's own `class NotFound(AppError):`, `try` .. `except` .. `else`, a bare `raise` and `raise X(..) from e` run as written; a caught error reads as Python writes it (`list index out of range`). This holds in a `.py` file and in a program with a `try` of two `except` lines (an error before); elsewhere a lone `except` still takes every error. Whole model-written Python programs unchanged: 14 → 15 of 30 ([docs/DESIGN_V26.md](docs/DESIGN_V26.md)).
- **One object under all its names, in a `.py` file.** `n = root; n = n.next; n.next = Node(k)`, `out.append(row); row.append(1)`, `same = acc`, `xs += [1]` inside a function: every name of a list, map or object is that object, as in Python, so trees, graphs and linked lists work as written. 2,500 random programs built to tell the two apart print what CPython prints. `.ahs` files keep value semantics ([docs/DESIGN_V69.md](docs/DESIGN_V69.md)).
- **Python-style loops at speed.** A method call on a `class` object in a loop lends the object to the method instead of copying it, `ops[name](a, b)` calls the right function at once, and `.py` remainders and `str(i)` keys are single steps. Median of 15 runs, ms, before / now / CPython 3.13: a method called a million times 299 / 73 / 84; counting with `d[str(i % 100)]` in a `.py` file 73 / 43 / 76; functions called from a map 443 / 128 / 98, still behind Python there ([bench/pyspeed](bench/pyspeed/README.md), [docs/DESIGN_V29.md](docs/DESIGN_V29.md)).
- **Number and tuple keys, `defaultdict` and `Counter`.** `d[3]`, `seen[(r, c)]`, `d[1.5]`, `{i: i * i for i in range(n)}`, `defaultdict(list)`, `defaultdict(lambda: [0, 0])` and `Counter(words).most_common(3)` run as written, in every engine and in built programs; `for k in d`, `keys`, `items` and printing give each key as its value, and number keys are walked in number order. Habit programs the same as Python: 170 → 177 of 184; whole model-written programs unchanged: 17 → 19 of 30 ([docs/DESIGN_V30.md](docs/DESIGN_V30.md)).
- **A `.py` file walks its maps as Python does.** In a file read by Python's rules a map keeps the order its keys came in: `print(d)`, `for k in d`, `d.items()` and `json.dumps(d)` follow it, a changed key keeps its place, and `json.loads` keeps the order of the text. Removing a key stays one step (10,000 of 20,000 keys in 16 ms; Python 20 ms). `.ahs` files walk in key order as before. Whole model-written programs unchanged: 19 → 20 of 30 ([docs/DESIGN_V31.md](docs/DESIGN_V31.md)).
- **`*args`, `nonlocal`, slice assignment and set operators.** `def f(a, *args, **kwargs)`, `f(*xs, **opts)`, `print(*xs)`, `zip(*rows)`, a function value called with `*args` (a wrapper that passes everything on), `nonlocal n`, `xs[a:b] = ys`, `xs[::2] = ..`, `del xs[a:b]`, and `|`, `&`, `^`, `<<`, `>>` on Ints and `|`, `&`, `^`, `-` on sets now run as in Python. Habit programs the same as Python: 179 of 186 → 187 of 189; whole model-written programs unchanged: 20 → 22 of 30 ([docs/DESIGN_V33.md](docs/DESIGN_V33.md)).
- **Decorators and `re`.** `@cache` and `@lru_cache` keep each result inside the function itself (recursion as deep as in Python), a decorator of your own works with arguments and stacked, and `import re` runs `search`, `findall`, `sub` (with a text or a function), `split`, `compile` and match groups on a matcher of its own, with no new dependency: on 6,000 random patterns and texts it gives Python's answer in 5,999. Habit programs the same as Python: 191 of 192 ([docs/DESIGN_V34.md](docs/DESIGN_V34.md)).
- **Every run can be seen before and undone after.** Letting a model run scripts is a matter of trust, and `shutil.rmtree` has no second chance. In Ahsare it has: each run keeps what it takes to reverse it, so `ahsare undo` puts changed files, moved files and deleted folders back to the byte (and refuses when someone changed them since). `ahsare plan` runs the program on a layer over the disk and prints the difference, `ahsare apply` carries it out, `ahsare atomic` leaves no trace of a program that fails. 3,000 random programs of file changes were run, undone, planned and applied with no byte different. What other programs do (`git`, `rm`) is not covered, and the tool says so ([docs/DESIGN_V68.md](docs/DESIGN_V68.md)).
- **The scripts an agent writes every day.** `os`, `pathlib`, `glob`, `subprocess`, `csv`, `argparse`, `datetime`, `itertools`, `random` (Python's numbers for the same seed), `hashlib`, `json.dumps(.., indent=2)` and the other everyday modules are in the one binary, with nothing to install; `ahsare -c "..."`, `ahsare - <<'EOF'` and `ahsare file.py` run a program the way `python3` is called, and `ahsare py ..` does it by Python's rules. With them came `yield`, `with` over a class, `@property`, operator methods and `else` after a loop. On 55 scripts of everyday work, compared with CPython byte for byte (output, exit status, files left behind): 4 → 50 the same ([bench/everyday](bench/everyday/README.md), [docs/DESIGN_V64.md](docs/DESIGN_V64.md)).
- **Every core, with no change to the program.** Ahsare finds the functions that change nothing outside themselves (no output, no file written, no outside list or name changed) and runs a comprehension that calls them, or the calls a `for` loop makes on every pass, on all cores. Output, its order and the error report stay those of one core; short work starts no thread. On 4 cores: finding primes by trial division 3x faster than on one core (0.63 s; Python 18.0 s), the Mandelbrot set 3x, word counts over 200 files 2.3x (0.28 s; Python 0.56 s). `AHSARE_THREADS=1` turns it off ([docs/DESIGN_V38.md](docs/DESIGN_V38.md)).
- **Built programs on every core too.** `ahsare build` spreads the same work over every core, and also `map(f, xs)`, `sum(f(x) for x in ..)` and loops whose call sits under an `if` (the condition is worked out ahead with it). On 4 cores against the previous build: primes by trial division in a `.py` program 1.61 s to 0.26 s (Python 29.8 s), the Mandelbrot set 3.8x, word counts 2.4x; the one-core build got faster on the way (a counter `i += 1` in a function is a plain number, Python's `%` one division). macOS builds use every core too since [docs/DESIGN_V117.md](docs/DESIGN_V117.md), and the interpreter takes a loop's call under an `if` as well ([docs/DESIGN_V79.md](docs/DESIGN_V79.md)). Built loops over a list (`for t in texts:`), not only over a range, are spread too ([docs/DESIGN_V120.md](docs/DESIGN_V120.md)). So are loops that append their results to a list (`out.append(f(x))`, [docs/DESIGN_V125.md](docs/DESIGN_V125.md)). So are `for k, v in m.items()` loops whose call works on the value ([docs/DESIGN_V128.md](docs/DESIGN_V128.md)). The interpreter spreads both kinds too ([docs/DESIGN_V129.md](docs/DESIGN_V129.md)), and both spread loops whose call reads the key and the value, `f(k, v)` ([docs/DESIGN_V133.md](docs/DESIGN_V133.md)). A call under nested `if`s or on the `else` side is taken too ([docs/DESIGN_V137.md](docs/DESIGN_V137.md)). So is a different call on each side of an `if` ([docs/DESIGN_V140.md](docs/DESIGN_V140.md)). The interpreter takes Ahsare's own `for k, v in m` too ([docs/DESIGN_V143.md](docs/DESIGN_V143.md)). Both take `for i, x in enumerate(xs)` loops ([docs/DESIGN_V150.md](docs/DESIGN_V150.md)) and `for a, b in zip(xs, ys)` loops ([docs/DESIGN_V151.md](docs/DESIGN_V151.md)). Both keep their worker threads between jobs, so short jobs, like a table built a row at a time, are spread too ([docs/DESIGN_V155.md](docs/DESIGN_V155.md)).
- **An agent's tools become functions, and one script replaces a hundred tool calls.** A model that works through tools pays for every call twice: a round trip, and the whole result in its context. In a tool script the calls happen inside the program and only what it prints comes back ([docs/DESIGN_V13.md](docs/DESIGN_V13.md)):

  ```text
  orders = tool("desk.list_orders", {"status": "paid", "from": "2026-09-01"})["items"]
  late = [o for o in orders if tool("desk.get_order", {"id": o["id"]})["shipping_address"].contains("Izmir")]
  print(late.len, "of", orders.len)
  ```

  - `ahsare mcp --tools tools.json` is an MCP server that stands in front of the servers of a tools file (the `mcpServers` layout clients already use) and shows a model two tools in place of all of theirs: `ahsare_tools` (one-line signatures) and `ahsare_run` (run a script).
  - Measured with one model on a made-up back office of 14 tools ([bench/toolscripts](bench/toolscripts/README.md)): a job that takes 203 direct tool calls took 205 agent steps, 178 s and 73,000 tokens above an empty session; as an Ahsare script, 6 steps, 22 s and 7,800 tokens, with the same answer. On three smaller jobs (9 to 52 calls) the tokens fell to between a half and a third. A Python script that calls the same tools gets the same saving; the numbers are level with it, and 1,000 to 2,000 tokens behind on the small jobs.
  - What Python does not bring is in the language and its runner: a script has no files, no network and no process to start, only `tool`; names and argument names that are written out are checked against the tools before anything runs; a tool that changes something is only planned on the first run, and the second carries out exactly the approved list and stops at the first call that differs; the number of calls, the time and the size of the output are bounded. No container is involved: the gateway is the same single binary.
  - The idea of letting a model write code that calls its tools is not ours (Cloudflare's Code Mode runs JavaScript in isolates, Anthropic's code execution runs Python in a sandbox). Here the language is the sandbox.
  - A plain `for` loop that calls a tool once per element does not wait for one answer after another: its reads are asked for up to eight at a time, with nothing written for it, also a read that follows from the answer of the one before it ([docs/DESIGN_V16.md](docs/DESIGN_V16.md)). The scripts models wrote for the benchmark, unchanged, against a server that takes 100 ms per call: the 203-call job went from 20.5 s to 3.4 s, all ten scripts together from 50.9 s to 11.1 s, with the same output; the Python scripts for the same jobs make their calls one at a time (22.8 s for the 203-call job). A program sees what it would have seen: only tools marked as reads are asked ahead, an answer goes only to the call with the same tool and arguments, and a change that is carried out throws away what was read before it.
  - A script that is run again does not have to ask again ([docs/DESIGN_V17.md](docs/DESIGN_V17.md)). `ahsare run --tools t.json --record run.tape s.ahs` writes every call and its answer to a file; `ahsare run --replay run.tape s.ahs` runs a script, changed or not, against those answers with no server at all, and with `--tools` only the calls the tape lacks go out. Answers are found by the tool and its exact arguments, not by their place in the run; a call the tape does not hold stops the run and says so. The gateway does it by itself: a script that was changed is given what a run read in the last two minutes, the same script again asks again, and a change that is carried out throws the kept answers away. The ten benchmark scripts against a server that takes 100 ms per call: 0.44 to 3.4 s the first time, 4 to 8 ms from the tape with no call to the server. A tape gives what was recorded and cannot see that the data has changed since, which is why it is asked for.
- **A function says what it needs, and the language looks for the input that breaks it.** Contract lines stand at the head of a function, with no library and no test file ([docs/DESIGN_V10.md](docs/DESIGN_V10.md)):

  ```text
  fn median(xs: List) -> Float:
      ensures result >= min(xs) and result <= max(xs)
      example median([3, 1, 2]) == 2.0
      s = sorted(xs)
      ...
  ```

  - `requires` is the caller's duty and `ensures` the function's. A broken line stops the program and names the function, the condition and the values: ``Requirement not met: `withdraw` requires amount <= balance (line 3); here amount = 500, balance = 120``. `try` does not swallow it.
  - `ahsare check` refuses a call with written-out arguments that breaks a `requires` line before anything runs.
  - `ahsare test file.ahs` evaluates the `example` lines, then calls every function with made-up input and prints the one that breaks it as a call to paste: `median([])`. The same seed makes the same calls.

  None of these ideas is new (Eiffel, Dafny, property-based testing). Here they are part of the language and its commands, on every engine, with messages written for the model that has to fix the code.
- **A line can be proved, and a proved line costs nothing.** `ahsare prove file.ahs` settles the contract lines of a function for every input, not only the ones a test tried ([docs/DESIGN_V15.md](docs/DESIGN_V15.md)):

  ```text
  fn bsearch(xs: List[Int], target: Int) -> Int:
      ensures result >= -1 and result < len(xs)
      ensures result == -1 or xs[result] == target
      lo = 0
      hi = len(xs)
      while lo < hi:
          mid = (lo + hi) / 2
          ...
  ```

  ```text
  function  proved  bsearch: for every List[Int] xs; Int target
                    ensures result >= -1 and result < len(xs)  (line 2)
                    ensures result == -1 or xs[result] == target  (line 3)
                    no such input stops it with an error
  ```

  - A line is `proved`, `FAILED` with the call that breaks it (`bad_abs(-4)`, run before it is shown), or `open` when neither could be settled; an open function is tested as `ahsare test` does.
  - A loop takes lines of its own at the head of its body: `invariant cond` (what every pass keeps) and `decreases amount` (why the loop ends). They are checked when the program runs, like the contract lines, and proved by `ahsare prove`.
  - `ahsare run` and `ahsare build` leave out the check of every line that is proved, so such a program runs as if the lines were not there, and the JIT and the typed C path take it. `--all-checks` keeps every check.
  - The proof is made by the `ahsare` binary itself: there is no solver to install. It reads whole numbers, Bools and lists of whole numbers; lines about text, Floats, maps or records stay `open`.
  - A line can speak of every element of a list, in the language's ordinary expressions: `all([x != target for x in xs])`, `all([xs[j] < target for j in 0..lo])`, `any([x == 7 for x in xs])` and `xs == xs.sorted` in a `requires`, `ensures` or `invariant` line are proved as statements about all elements. With `requires xs == xs.sorted` the search above is proved to miss nothing (`ensures result != -1 or all([x != target for x in xs])`), a loop that pushes is proved to build a sorted list, and because proved lines are not checked, 200,000 searches of a 200,000-element list take 0.04 s with every line in place, as without them ([docs/DESIGN_V23.md](docs/DESIGN_V23.md)). `xs.sorted == old(xs).sorted` says a list holds the elements it held: an insertion sort is proved whole, in order and with its elements, and a bubble sort is proved to keep its elements, with no loop line about them ([docs/DESIGN_V32.md](docs/DESIGN_V32.md)). A partition that swaps under an `if` is proved whole too: where it splits, both sides and the elements ([docs/DESIGN_V35.md](docs/DESIGN_V35.md)). A function whose proofs hold keeps them when the program is run though other functions are untyped: it tests the kinds of its arguments on entry, and a program that reads its input and sorts and splits 500 numbers 120 times ran in 0.1 s instead of 133 s ([docs/DESIGN_V37.md](docs/DESIGN_V37.md)).
  - Proved is not yet right: the lines may say too little. `ahsare prove file.ahs --faults` plants small faults in every proved function, one at a time (`<` for `<=`, `+` for `-`, a number one higher, an update left out), and lists the ones after which every line is still proved, each with a call that was run on both bodies: ``line 5, `>` became `>=`: then count_positive([0]) returns 1, not 0``. Written back as an `example` line, that call closes the gap, and `ahsare prove file.ahs --fix` writes those lines into the file itself ([docs/DESIGN_V20.md](docs/DESIGN_V20.md)).
  - `ahsare skill` prints a short page for models: write Python, run it with `ahsare`. `ahsare skill language` has the rest (working order, what differs from Python, how to read `prove`); `ahsare skill --install .claude/skills` writes the folder [skills/ahsare/](skills/ahsare/).

  Proving programs against their contracts is what Dafny, SPARK, Why3 and, for Python, CrossHair do, and Anthropic's research language Rattle is built around it. What is here: the proof is one command of an ordinary scripting language, the answer is a call to paste or a line that no longer costs anything, and nothing has to be annotated before the first run.
- **One program, one output on every engine.** The interpreter (it runs instruction lists and turns loops and functions that run often into machine code in process, [docs/DESIGN_V18.md](docs/DESIGN_V18.md)), the whole-program Cranelift JIT of `--jit`, the typed C backend and the dynamic C runtime print the same output and stop at the same limits (call depth 1000, 10000000 iterations per loop) with the same messages (`ahsare profile`); the interpreter alone also bounds expression nesting (20000). CI builds the 28 benchmark programs and the examples with `-O3` and compares them with the interpreter byte for byte, and runs the differential tests under AddressSanitizer and UndefinedBehaviorSanitizer.
- **AI memory is too big.** `ahsare quantize --bits 4|8` stores real Hugging Face models as grouped integers with AVX2 kernels. TinyLlama-1.1B goes from 2.2 GB to 808 MB, with perplexity 3.43 → 3.52. Weights are memory-mapped, and there are int8 KV and embedding tables and grouped-query attention.

## First task with an agent

A model does not need to know Ahsare in advance. Give it [docs/AGENT_GUIDE.md](docs/AGENT_GUIDE.md), a one-page primer whose examples are run by the tests, and the tools its host allows:

| The agent has | It can deliver |
| :--- | :--- |
| Chat only | Source and the output it expects, saying that nothing ran |
| A terminal | A program that passes `ahsare verify` on expected outputs written from the task |
| Only the MCP server | Static reports (`ahsare_check_program`) and capabilities (`ahsare_capabilities`); no MCP tool runs a program |

With a terminal, task 26 of the token benchmark runs like this (from the repository root, after `cargo build --release -p ahsare-cli`):

```bash
cd bench/tokens/tasks/26-safe-divide
ahsare version --json                                  # which build, engines and report versions
echo '{"cases": [{"name": "task 26", "stdout_file": "expected.txt"}]}' > cases.json
ahsare verify main.ahs --cases cases.json --save-report v1.json   # exit 0: ok
```

`main.ahs` is one line, `for a, b in [[10,2],[5,0],[9,3]]: "{a} / {b} = {a / b else "error: division by zero"}"`, and prints `10 / 2 = 5`, `5 / 0 = error: division by zero`, `9 / 3 = 3`. The record says `ok: true`, with the static check, the case's status (`passed`) and the ids of the source and of this run. A wrong line would give `wrong_stdout` with the line number, and a non-zero exit. After the next edit, `--since v1.json` lists only the cases whose result changed. Where Ahsare differs from Python (integer `/` truncates toward zero, a value line prints itself, `else` never hides overflow) is on the guide's first screen.

## The language in one screen

```ahsare
# Functions read like math; a case list replaces if/elif chains.
square(n) = n * n

grade(score) =
    "A" if score >= 90
    "B" if score >= 80
    "F"

# A line that is a value prints it. `it` is the element of a nameless loop.
for [95,85,40]: "{it}: {it.grade}"
1 to 10 where it.even

# Data: csv, columns with a dot, elementwise arithmetic, matrices with @.
rows = csv("item,price,qty\napple,50,3\nmilk,120,2")
"total: {(rows.price * rows.qty).sum}"
[[1,2],[3,4]] @ [[5,6],[7,8]]

# `else` catches a failing value; numbers and lists are conditions.
for a, b in [[10,2],[5,0]]: "{a} / {b} = {a / b else "undefined"}"
"empty" if [] else "items"

# Records with methods that update them.
model Account(owner, balance):
    deposit(amount):
        balance += amount
        "{owner}: {balance}"

acc = Account("Ayse",100)
acc.deposit(50)

# Units and secrets are checked before the program runs.
"speed: {100.0 Meter / 8.0 Second}"
```

Output (identical with `ahsare run`, `ahsare build` and, for integer programs, `ahsare run --jit`):
```text
95: A
85: B
40: F
[2, 4, 6, 8, 10]
total: 390
[[19, 22], [43, 50]]
10 / 2 = 5
5 / 0 = undefined
items
Ayse: 150
speed: 12.5 Meter/Second
```

Ordinary control flow and state read the way a Python-trained model writes them:

```ahsare
total = 0
seen = []
fn note(x):
    seen.push(x)        # a function updates the script's variables: no `global`
    total += x

for i in 1..100:
    if i % 2 == 0: continue
    if i > 7: break
    note(i)
print(total, seen, 2 ** 10, 1 < total < 20, not 9 in seen)
seen.insert(0, 0)
seen.remove(5)
print(seen, seen[0..2], round(2.5), round(3.14159, 2))
```

It prints `16 [1, 3, 5, 7] 1024 true true` and `[0, 1, 3, 7] [0, 1] 3 3.14`. Python's own spellings (`def`, `True`, `range(n)`, `lambda`, `class`) run as written, as the list above says. A habit Ahsare does not take gets the Ahsare spelling in the error, and an uncaught error names its line:

```text
error: Expected `:`, found LBrace. Hint: a block starts with `:` and an indented body; there are no braces
  --> main.ahs:2
   |
 2 | if x == 1 {
   | ^^^
error: unknown symbol `null`
  --> main.ahs:1
   |
 1 | x = null
   | ^^^
   = help: there is no null value: give a fallback with `a else b`, or use a value such as `-1` or `""`
```

The whole syntax on one page, as one program the test suite runs, is [docs/QUICK_REFERENCE.md](docs/QUICK_REFERENCE.md) (`ahsare guide` prints it). The full rules are in [docs/SPECIFICATION.md](docs/SPECIFICATION.md), whose examples are run by the test suite, and the design and measurements in [docs/DESIGN_V2.md](docs/DESIGN_V2.md) and [docs/DESIGN_V4.md](docs/DESIGN_V4.md). The Python-style forms (`fn`, `print`, `let`, `if`/`elif`, comprehensions) still work, and Turkish keywords are first-class (`işlev`, `eğer`, `için`, `yaz`).

## What is in the box

**Ahsare (`0.4.0-alpha.14`)** is open-source (`Apache-2.0`) and written in Rust. It is alpha software: interfaces and file formats may change.
1. **Indented bilingual (EN/TR) syntax** with functions, `model` records, `List`/`Map`, `serde_json`-backed JSON, an interactive **REPL** (`ahsare repl`), a canonical **formatter** (`ahsare fmt`), source-mapped diagnostics and a call-tree/latency **tracer** (`ahsare trace`). Programs run on an **interpreter** that executes instruction lists and translates loops and functions that run often into machine code in process (Cranelift; no C compiler needed). Python spellings and `.py` files are read by the same front end.
2. **Compile-time checks beyond standard types:** physical/financial units (`Meter`, `Second`, `USD`), `secret(...)` information-flow checks and explicit function capabilities (`uses FileSystem`). These are static-checker features of the interpreter; there is no cryptographic memory pinning or wiping.
3. **Native C99 AOT (`ahsare build`):** programs are compiled through `clang -std=c99 -O3 -g` (with `#line` directives) into native executables. Integer-only programs use plain C `int64_t`/`bool` with checked arithmetic; every other program (lists, strings, maps, models, JSON, units of measure, the standard library) uses an embedded reference-counted C runtime that reproduces the interpreter's values and output. All 28 benchmark tasks compile natively and print exactly the interpreter's output; differential tests run the native binaries under AddressSanitizer/UBSan.
4. **A small 1.58-bit AI toolkit:**
   - **AI-DSL kernels (`ahsare-ai-dsl`, `ahsare kernel-check`):** a 3-line tensor kernel DSL. `verify_shapes` proves *symbolic shapes* only (and signature validity); it says nothing about numerical correctness. Semantic rules (dtype of `rms`, one projection per weight, role/size consistency, literal dimensions) are enforced when the kernel is lowered to the IR. Numerics are checked by running a backend against the reference evaluator.
   - **Backends:** the reference evaluator runs any lowered kernel. The C99, WGSL and CUDA generators implement **only packed ternary `t158` weights and 1-2 projections**; kernels with `f32` / `sp24` / `lr` weights are reported as unsupported by those backends (never silently compiled as ternary).
   - **SafeTensors, `.ahsq` and `ahsare quantize` (`ahsare-safetensors`):** Hugging Face Llama/Mistral import, 8-bit and 4-bit grouped quantization and post-training absmean ternarisation into a persistent `.ahsq` file, a memory-mapped runner (`ahsare infer`) and `ahsare infer --demo`, a tiny randomly initialised Transformer that demonstrates the pipeline.
   - **MCP server (`ahsare mcp`):** a stdio JSON-RPC server with seven default tools and an [opt-in single saved change](docs/GOALS.md#ownership-and-one-approved-mcp-write). Default tools include `ahsare_context` for compact inspection and preview, `ahsare_capabilities` and `ahsare_check_program` for general programs (the same report and ids as `check --json`, also as `structuredContent`; no tool runs a program), and four AI-DSL/quantization tools.

## Türkçe özet

[Türkçe ve İngilizce değişiklik önizleme](examples/ai/intent/README_TR.md) ile iki dilde aynı kargo eşiğini değiştirebilirsiniz. [50 hedef](docs/AI_INTENT_TR.md) ve [ölçümlerin sınırları](bench/intent/README_TR.md) geliştirme dalındadır.

[Ahsare kodu öneren model](examples/ai/code/README.md) ve [36 hedef](docs/AI_CODE_TR.md) için [iki girdili işlevler, sınır denetimi ve token ölçümleri](docs/AI_ORDER_TR.md) geliştirme dalındadır.

[30 yeni hedef](docs/AI_NEXT_TR.md) ve [çıktı katmanını uyarlama deneyi](docs/AI_ADAPT_TR.md) geliştirme dalındadır.

[Ahsare yapay zekâ paketi](lib/ai/README.md) ile eğitim durumunu kaydedip kaldığınız yerden devam edebilirsiniz. [Ölçek deneyleri](docs/AI_SCALE_TR.md) iki milyonu aşan modellerin hangi sınamalarda basit bir tahmin yönteminin gerisinde kaldığını gösterir.

[Ahsare ile küçük bir Transformer eğitin](examples/ai/README.md), [60 hedefi](docs/AI_ROADMAP_TR.md) ve [deney sonuçlarını](docs/AI_RESULTS_TR.md) inceleyin. [Yerel işlemler](docs/LOCAL.md) desteklenen kuralları model çağırmadan çözer.

- **Amaç:** Yapay zekânın yazdığı ve okuduğu kodun token maliyetini düşüren, Python kadar okunur bir dil. 28 ölçüm görevinde Python'dan **%31 daha az** token harcıyor ve 28 görevin hepsinde Python'dan kısa. JavaScript'ten %46, Rust'tan %52, C'den %71 daha az harcıyor (`o200k_base`, gerçek tokenizer). Bu ölçüm elle, dilin kısa biçimleriyle yazılmış çözümler içindir; ajan denemelerinde modellerin yazdığı programlar Python ikizleri kadar uzun çıktı (1,05 kat, [docs/DESIGN_V13.md](docs/DESIGN_V13.md)).
- **Sözdizimi:**
  - Tek başına duran değer satırı kendini yazar.
  - `kare(n) = n * n` gibi matematik tanımları ve koşul listeleri var.
  - İsimsiz döngüler (`for xs: it * 2`), `tekrarla n:` ve `1 ila 10 olan it.even` süzgeci var.
  - `a.gcd(b)` biçiminde her fonksiyon noktayla çağrılabilir.
  - `a / b else "tanımsız"` hata yedeği; taşma, sınır ve dosya hatalarını yutmaz. Karar hatanın türüne bağlıdır, ileti metnine değil.
  - Sayılar ve listeler koşul olabilir.
  - Listelerde eleman bazında aritmetik, `csv` ve `a @ b` matris çarpımı var.
  - Kaydı güncelleyen metotlu `model`ler var.
  - Türkçe anahtar sözcükler tam desteklenir.
  - Döngüden çıkış ve atlama (`kır` / `break`, `devam` / `continue`), boş blok (`geç` / `pass`), `**` üs alma, `a < b < c` zincirleme karşılaştırma, `*=`, `/=`, `%=`, `0..=n` ve `1e3` var.
  - Fonksiyonlar betiğin değişkenlerini `global` yazmadan okur ve `sayac += 1` ile günceller.
  - Listelerde `insert`, `remove`, `pop(i)`, `count` ve `xs[a..b]` dilimleri; `round`, `floor`, `ceil`, `sqrt`, `pow` var.
  - Ahsare'nin almadığı alışkanlıklar (süslü parantezli blok, `x++`, `null`, `xs.length`) hata iletisinde Ahsare yazımıyla karşılanır; yakalanmayan hata satır numarasını söyler. Python'un kendi yazımları ise aşağıdaki gibi çalışır.
  - Python gibi yazılan çalışır: `def`, `True`, `None`, `f"{x:.2f}"`, `range(n)`, `x // 2`, `sorted(xs, key=lambda p: p[1])`, varsayılan ve adlı argüman, `match`, `assert` artık hata değil; her biri Ahsare'nin zaten yaptığı işe çevrilir. Yalnızca önceden hata veren programlar başka okunur. Bir alışkanlık taşıyan 110 küçük Python programından 27'si Python'la aynı çıktıyı veriyordu, şimdi 89'u. `.ahs` dosyasında Ahsare Python değildir: `7 / 2` 3 verir, `-7 % 3` -1 verir; `.py` dosyası Python'un sonucunu alır, `class` ve sayı anahtarları sonraki adımlarda geldi (aşağıda) ([docs/DESIGN_V21.md](docs/DESIGN_V21.md)).
  - Dosya, komut satırı ve girdi, bir betikte olduğu gibi: `with open(yol) as f:`, `f.read()`, `for line in f:`, `f.write(..)`, `json.load(f)`, `sys.argv`, `sys.exit(3)`, `input()`, `sys.stdin.read()`, `print(x, end="")` yazıldığı gibi çalışır; `ahsare run prog.ahs bir iki < girdi.txt` programa argümanlarını ve girdisini verir. Yanında `try` .. `finally`, sözlükte `pop` ve `setdefault`, kümeler, `ord` / `chr`, `%` ve `.format` metinleri, `heapq`, `bisect`, `deque` geldi; `def` ile yazılmış bir fonksiyonu yalnızca çağıran satır Python'daki gibi hiçbir şey yazmaz. Alışkanlık programları 174'e çıkarıldı: 94'ü Python'la aynı çıktıyı veriyordu, şimdi 144'ü. Araçlarla ya da `--sandbox` ile çalışan program bu yoldan dosyaya, argümana ya da girdiye ulaşamaz. Modellerin yazdığı 30 tam programdan 10'u çalışıyordu, bu adımdan sonra 11'i: onları `class`, iç içe `def` ve fonksiyonun değer olması durduruyordu, bunları bir sonraki adım ele aldı ([docs/DESIGN_V22.md](docs/DESIGN_V22.md)).
  - Sınıflar, iç içe fonksiyonlar ve değer olarak fonksiyon: `class Ad:` (`__init__`, metotlar, miras, `@dataclass`, `__str__`), `def` içinde `def`, `ops[ad](a, b)`, `apply(f, x)` ve her yerde `lambda` yazıldığı gibi çalışır. Dile yeni bir değer türü gelmedi: sınıf bir `model` ve fonksiyonlara, iç fonksiyon okuduğu isimleri alan düz fonksiyona çevrilir; bu yüzden derlenmiş program ve tarayıcı da çalıştırır. `if not bulunan:` boş değeri yanlış sayar. 174 alışkanlık programında 144 → 156. Sınır: `.ahs` dosyasında nesne hâlâ bir değerdir, aynı nesnenin iki adı birbirinin değişikliğini görmez; `.py` dosyasında aşağıdaki adımdan beri görür ([docs/DESIGN_V24.md](docs/DESIGN_V24.md)).
  - `.py` dosyası Python'un sonucunu alır: `7 / 2` 3.5, `-7 % 3` 2 verir, `ad or "yok"` bir değer verir, tırnak ve kaçışlar Python'unki gibidir, `print` `True`, `None`, `3.0`, `['a', 'b']` yazar. `.ahs` dosyaları eskisi gibi. 174 alışkanlık programında 156 → 162 ([docs/DESIGN_V25.md](docs/DESIGN_V25.md)).
  - Birden çok `except`, her biri kendi hata türü için: `except ValueError as e:` ile `except KeyError:` yan yana, `except (A, B):`, `except LookupError:`, programın kendi `class NotFound(AppError):` sınıfı, `try` .. `except` .. `else`, tek başına `raise` ve `raise X(..) from e` yazıldığı gibi çalışır; yakalanan hata Python'un yazdığı gibi okunur. Bu `.py` dosyalarında ve iki `except` satırlı bir `try` taşıyan programlarda geçerli; başka yerde tek `except` eskisi gibi her hatayı yakalar. Modellerin yazdığı 30 tam programda 14 → 15 ([docs/DESIGN_V26.md](docs/DESIGN_V26.md)).
  - Bütün adlarıyla tek nesne, `.py` dosyasında: bir listenin, sözlüğün ya da nesnenin her adı Python'daki gibi o nesnenin kendisidir; ağaçlar, graflar ve bağlı listeler yazıldığı gibi çalışır. Farkı bulmak için üretilmiş 2.500 rastgele program CPython ile aynı çıktıyı verir. `.ahs` dosyaları değer anlamını korur ([docs/DESIGN_V69.md](docs/DESIGN_V69.md)).
  - Python tarzı döngüler hızlandı: döngüde `class` nesnesinin yöntemini çağırmak nesneyi kopyalamadan ödünç veriyor, `ops[ad](a, b)` doğru fonksiyonu doğrudan çağırıyor. 15 çalıştırmanın ortancası, ms, önce / şimdi / CPython 3.13: milyon yöntem çağrısı 299 / 73 / 84; `.py` dosyasında `d[str(i % 100)]` ile sayma 73 / 43 / 76; sözlükteki fonksiyonları çağırma 443 / 128 / 98, burada hâlâ Python'un gerisinde ([docs/DESIGN_V29.md](docs/DESIGN_V29.md)).
  - Sayı ve demet anahtarları, `defaultdict` ve `Counter`: `d[3]`, `gorulen[(r, c)]`, `d[1.5]`, `{i: i * i for i in range(n)}`, `defaultdict(list)`, `defaultdict(lambda: [0, 0])` ve `Counter(kelimeler).most_common(3)` yazıldığı gibi çalışır, her motorda ve derlenmiş programda; `for k in d`, `keys`, `items` ve yazdırma anahtarı kendi değeriyle verir, sayı anahtarları sayı sırasıyla gezilir. 184 alışkanlık programında 170 → 177; modellerin yazdığı 30 tam programda 17 → 19 ([docs/DESIGN_V30.md](docs/DESIGN_V30.md)).
  - `.py` dosyası sözlüklerini Python gibi gezer: Python kurallarıyla okunan bir dosyada sözlük anahtarların geldiği sırayı korur; `print(d)`, `for k in d`, `d.items()` ve `json.dumps(d)` bu sırayı izler, değeri değişen anahtar yerinde kalır, `json.loads` metnin sırasını korur. Silme tek adımda kalır (20.000 anahtardan 10.000'i 16 ms'de; Python 20 ms). `.ahs` dosyaları eskisi gibi anahtar sırasıyla gezer. Modellerin yazdığı 30 tam programda 19 → 20 ([docs/DESIGN_V31.md](docs/DESIGN_V31.md)).
  - `*args`, `nonlocal`, dilim atama ve küme işlemleri: `def f(a, *args, **kwargs)`, `f(*xs, **opts)`, `print(*xs)`, `zip(*satırlar)`, her şeyi olduğu gibi ileten bir sarmalayıcı, `nonlocal n`, `xs[a:b] = ys`, `xs[::2] = ..`, `del xs[a:b]`, sayılarda `|`, `&`, `^`, `<<`, `>>` ve kümelerde `|`, `&`, `^`, `-` artık Python'daki gibi çalışır. Python'la aynı çıktı veren alışkanlık programı 179 / 186 → 187 / 189; modellerin yazdığı 30 tam programda 20 → 22 ([docs/DESIGN_V33.md](docs/DESIGN_V33.md)).
  - Süsleyiciler ve `re`: `@cache` ve `@lru_cache` sonuçları işlevin kendi içinde saklar (özyineleme Python'daki kadar derin), kendi süsleyiciniz argümanla ve üst üste çalışır; `import re` ile `search`, `findall`, `sub` (metinle ya da işlevle), `split`, `compile` ve eşleşme grupları yeni bir bağımlılık olmadan kendi eşleştiricimizle çalışır: 6.000 rastgele desen ve metinde 5.999'unda Python'un cevabını verir. Python'la aynı çıktı veren alışkanlık programı 191 / 192 ([docs/DESIGN_V34.md](docs/DESIGN_V34.md)).
  - Bütün çekirdekler, programa dokunmadan: Ahsare dışarıda hiçbir şeyi değiştirmeyen fonksiyonları (ekrana ya da dosyaya yazmayan, dışarıdaki bir listeyi ya da adı değiştirmeyen) kendisi bulur; onları çağıran liste üretecini ve bir `for` döngüsünün her turda yaptığı çağrıları bütün çekirdeklerde çalıştırır. Çıktı, sırası ve hata raporu tek çekirdekteki gibidir; kısa iş iş parçacığı açmaz. 4 çekirdekte asal sayı bulma tek çekirdeğe göre 3 kat hızlı (0,63 s; Python 18,0 s), Mandelbrot 3 kat, 200 dosyada kelime sayma 2,3 kat (0,28 s; Python 0,56 s). `AHSARE_THREADS=1` kapatır ([docs/DESIGN_V38.md](docs/DESIGN_V38.md)).
  - Derlenen programlar da bütün çekirdeklerde: `ahsare build` aynı işi bütün çekirdeklere dağıtır; `map(f, xs)`, `sum(f(x) for x in ..)` ve çağrısı bir `if` altında olan döngüler de alınır (koşul da önceden hesaplanır). 4 çekirdekte, önceki derlemeye göre: `.py` programında asal sayı bulma 1,61 s'den 0,26 s'ye (Python 29,8 s), Mandelbrot 3,8 kat, kelime sayma 2,4 kat. Tek çekirdekte de hızlandı (fonksiyondaki `i += 1` sayacı düz sayı, Python'un `%` işlemi tek bölme). macOS'ta da bütün çekirdekler kullanılıyor ([docs/DESIGN_V117.md](docs/DESIGN_V117.md)); yorumlayıcı da `if` altındaki çağrıyı alıyor ([docs/DESIGN_V79.md](docs/DESIGN_V79.md)). Derlenen programlarda yalnız aralık değil, liste üzerinde dönen döngüler de (`for t in metinler:`) dağıtılıyor ([docs/DESIGN_V120.md](docs/DESIGN_V120.md)). Sonucunu bir listeye ekleyen döngüler de (`sonuc.append(f(x))`, [docs/DESIGN_V125.md](docs/DESIGN_V125.md)). Değer üzerinde çağrı yapan `for k, v in sozluk.items()` döngüleri de ([docs/DESIGN_V128.md](docs/DESIGN_V128.md)). Yorumlayıcı da bu iki türü dağıtıyor ([docs/DESIGN_V129.md](docs/DESIGN_V129.md)); ikisi de artık çağrısı anahtarı ve değeri birlikte okuyan döngüleri (`f(k, v)`) dağıtıyor ([docs/DESIGN_V133.md](docs/DESIGN_V133.md)). İç içe `if`'lerin altındaki ya da `else` tarafındaki çağrılar da alınıyor ([docs/DESIGN_V137.md](docs/DESIGN_V137.md)). Bir `if`'in iki dalındaki iki farklı çağrı da birlikte alınıyor ([docs/DESIGN_V140.md](docs/DESIGN_V140.md)). Yorumlayıcı Ahsare'nin kendi `for k, v in sozluk` döngüsünü de alıyor ([docs/DESIGN_V143.md](docs/DESIGN_V143.md)). İkisi de `for i, x in enumerate(liste)` döngülerini ([docs/DESIGN_V150.md](docs/DESIGN_V150.md)) ve `for a, b in zip(liste1, liste2)` döngülerini alıyor ([docs/DESIGN_V151.md](docs/DESIGN_V151.md)). İkisi de iş parçacıklarını işler arasında saklıyor; satır satır kurulan bir tablo gibi kısa işler de dağıtılıyor ([docs/DESIGN_V155.md](docs/DESIGN_V155.md)).
  - Geri alınabilen programlar: `ahsare plan betik.py` programı hiçbir dosyaya dokunmadan sonuna kadar çalıştırır ve neyi oluşturacağını, değiştireceğini, sileceğini gösterir; `ahsare apply` tam onu yapar. `ahsare undo` son çalıştırmanın dosyalara yaptığını geri alır, silinen klasör dahil. `ahsare atomic` hata veren programdan iz bırakmaz, `with transaction():` bir bloğu ya bütünüyle yapar ya hiç yapmaz. Rastgele 3.000 programda geri alma bayt bayt doğru. Programın başlattığı başka programların yaptığı geri alınmaz ([docs/DESIGN_V68.md](docs/DESIGN_V68.md)).
  - Kaldığı yerden sürme: yarıda hata veren betik düzeltilir ve `ahsare resume betik.py` ile sürdürülür; biten komutlar yeniden çalışmaz, dosyalar ikinci kez değişmez ([docs/DESIGN_V72.md](docs/DESIGN_V72.md)).
  - Neden bu sonuç: `ahsare why betik.py` son çıktı satırını hangi satırların, değerlerin ve koşulların ürettiğini, verinin geldiği dosyaya kadar gösterir ([docs/DESIGN_V73.md](docs/DESIGN_V73.md)).
  - Bir ajanın her gün yazdığı betikler: `os`, `pathlib`, `glob`, `subprocess`, `csv`, `argparse`, `datetime`, `itertools`, `random` (aynı tohumla Python'un sayıları), `hashlib`, `json.dumps(.., indent=2)` ve öteki günlük modüller tek dosyanın içindedir, kurulacak bir şey yoktur. `ahsare -c "..."`, `ahsare - <<'EOF'` ve `ahsare dosya.py` programı `python3` gibi çağırır; `ahsare py ..` aynısını Python kurallarıyla yapar. Yanında `yield`, sınıflı `with`, `@property`, işleç yöntemleri ve döngünün `else` bölümü geldi. CPython ile bayt bayt karşılaştırılan 55 gündelik betikte 4 → 50 ([docs/DESIGN_V64.md](docs/DESIGN_V64.md)).
  - Tek sayfalık başvuru: [docs/QUICK_REFERENCE.md](docs/QUICK_REFERENCE.md) (`ahsare guide` yazdırır, testlerde çalıştırılır).
- **Güvence:**
  - Onarım satırlı hatalar: yakalanmayan hata, satırdaki değerleri (`= here:`), oraya götüren çağrıları (`= called from line N:`) ve bu değerlerden çıkarılan onarım satırını (`= fix:`) yazar; `ahsare check` hata vermeyen dört yanlışı uyarır, `ahsare run --caught` `dene` bloğunun yuttuğu hataları gösterir ([docs/DESIGN_V11.md](docs/DESIGN_V11.md)).
  - Kanıt: `ahsare prove dosya.ahs` bir işlevin koşul satırlarını denenen girdiler için değil, her girdi için kanıtlar; satır yanlışsa onu bozan çağrıyı yazar, karar veremezse açık bırakır. Döngünün başına `değişmez koşul` ve `azalır miktar` satırları yazılabilir. Kanıtlanan satır program koşarken bir daha denetlenmez; çözücü kurmak gerekmez ([docs/DESIGN_V15.md](docs/DESIGN_V15.md)). `ahsare prove dosya.ahs --faults` kanıtlanan işlevlere tek tek küçük hatalar ekler ve satırların fark etmediği her hata için farkı gösteren çağrıyı yazar; `ahsare skill` modeller için beceri sayfasını verir ([docs/DESIGN_V20.md](docs/DESIGN_V20.md)). Bir satır listenin her elemanından söz edebilir: `all([x != hedef for x in xs])`, `any([...])` ve `xs == xs.sorted` biçimleri her eleman için kanıtlanır; ikili aramanın "bulamadıysam listede yok" sözü ve bir döngünün sıralı liste kurduğu böyle kanıtlanır, kanıtlanan satır koşarken hesaplanmaz ([docs/DESIGN_V23.md](docs/DESIGN_V23.md)). `xs.sorted == old(xs).sorted` satırı listenin aynı elemanları tuttuğunu söyler: eklemeli sıralama hem sıralı hem aynı elemanlarla tam kanıtlanır, döngünün elemanları koruduğunu araç kendisi bulur ([docs/DESIGN_V32.md](docs/DESIGN_V32.md)). `if` altında yer değiştiren ayırma (partition) fonksiyonu da tam kanıtlanır: ayırdığı yer, iki yanı ve aynı elemanlar ([docs/DESIGN_V35.md](docs/DESIGN_V35.md)). Kanıtı tutan bir fonksiyon, programın öbür fonksiyonları türsüz olsa da koşarken kanıtlı satırlarını denetlemez: girişte argümanlarının türünü sınar; girdisini okuyup 500 sayıyı 120 kez sıralayıp bölen bir program 133 sn yerine 0,1 sn sürdü ([docs/DESIGN_V37.md](docs/DESIGN_V37.md)).
  - Koşul satırları: işlevin başına `gerektirir` (çağıranın borcu) ve `sağlar` (işlevin borcu) yazılır; tutmayan satır programı durdurur ve işlevi, koşulu, değerleri söyler; `dene` bunu yutmaz. `ahsare test` ayrı test dosyası olmadan `örnek` satırlarını çalıştırır ve bir işlevi bozan girdiyi arayıp yapıştırılabilir bir çağrı olarak yazar (`ortanca([])`). Ayrıntı: [docs/DESIGN_V10.md](docs/DESIGN_V10.md).
  - Birim (`Meter`, `USD`), `secret` ve `uses` yetkileri çalıştırmadan önce denetlenir.
  - `ahsare check --json` YZ ajanlarına makinece okunur rapor verir: tek seferde en fazla üç bağımsız hata, her örnek için ayrı tanı kimliği, iç içe `it` ve yazım hatası uyarıları.
  - `--since` yalnız `--save-report` ile saklanan tam raporla karşılaştırır; fark raporu, başka dosyanın raporu ya da eski sürüm reddedilir. Yeniden denetlenmeyen hata "kapandı" sayılmaz.
  - `ahsare verify` programı denetler, her durumu ayrı ve boş bir klasörde zaman sınırıyla çalıştırır, çıktıyı, hata kanalını ve çıkış kodunu karşılaştırır; tek JSON kaydı verir ve çıkış kodu kayıttaki `ok` ile hiç çelişmez.
  - JSON'dan geçen ondalık sayı her motorda Float kalır (`1e16` geri okununca tamsayıya dönmez). `json_decode_exact`, Int aralığını aşan tamsayıyı, sıfıra yuvarlanan sayıyı ve tekrarlanan anahtarı bayt konumuyla reddeder.
  - `ahsare rule dedup` yinelenen olay kuralını örneklerden kurar: örneklere uyan aday kuralları süzer, açık kalan her karar için adayları ayıran en kısa girdiyi ve her seçimin çıktısını gösterir; küçük bir karar JSON'undan programı, `verify` durumlarını ve açıklamayı üretir. Geç gelen olay kararı verilmediyse program varsayım yapmaz, ilk geç olayda durur.
  - Geçersiz JSON her motorda aynı iletiyle ve aynı baytta reddedilir (`JSON decoding failed at byte N`); yorumlayıcı ve C çalışma kütüphanesi aynı ayrıştırıcıyı kullanır.
  - Tarayıcı hedefi: yorumlayıcı ve denetleyici içe aktarımsız bir WebAssembly modülü olarak çalışır (`scripts/build_web.sh`, tek dosyalık `ahsare.html`). CI ağ kapalıyken masaüstü ile aynı vektörleri (28 görev, 1200 Float, 225 JSON belgesi, kural durumları) karşılaştırır.
  - `ahsare mcp` aynı denetimi ve aynı kimlikleri MCP istemcilerine verir; hiçbir MCP aracı programı çalıştırmaz. `ahsare version --json` sürümü, commit'i ve bu makinedeki motorları söyler.
  - Ajanlar için tek sayfalık kılavuz: [docs/AGENT_GUIDE.md](docs/AGENT_GUIDE.md).
  - Ajan pilotu (6 görev × 4 kol × 2 tekrar, 48 oturum): her kolda her oturum gizli testlerin tamamını geçti, yanlış "geçti" kaydı yok. Ahsare bir ajana Python'dan ucuz gelmedi: kısa başvuruyla görev başına yaklaşık %3, tam kılavuzla yaklaşık %21 daha fazla token harcandı. Kural aracını hiçbir ajan kullanmadı. Ayrıntılar: [docs/AGENT_PILOT.md](docs/AGENT_PILOT.md).
- **Tek program, her motorda aynı çıktı:**
  - Yorumlayıcı (komut listeleri çalıştırır, sık dönen döngü ve fonksiyonları kendi içinde makine koduna çevirir; C derleyicisi gerekmez), `--jit` ile tüm programı derleyen Cranelift JIT, tipli C ve dinamik C çalışma kütüphanesi aynı çıktıyı verir ve aynı sınırlarda (1000 çağrı, döngü başına 10000000 tur) aynı iletiyle durur (`ahsare profile`).
  - `ahsare run` bu hıza kendiliğinden ulaşır: bir süre çalışan program arka planda derlenir ve saklanır, aynı program bir daha çalıştırıldığında yanıtı derlenmiş hali verir, çıktı aynıdır. İlk çalıştırma yavaşlamaz, birkaç milisaniyelik program hiç derlenmez, hata her zaman yorumlayıcının raporudur. `clang` yoksa ya da program derlenemiyorsa komut eskisi gibi yorumlayıcıdır ([docs/DESIGN_V14.md](docs/DESIGN_V14.md)).
  - `ahsare build` ile derlenen program on bir döngü programında CPython 3.13'ten 3,6 ila 83 kat hızlıdır: en az metin ve sözlük işinde, en çok tamsayı döngüsünde. Bu artık liste, metin, sözlük, kayıt ve ondalık sayı kullanan programlar için de geçerli. Makinede `clang` gerekir, derleme bir saniye kadar sürer; `secret`, `view`/`route` ve `table_*` yorumlayıcıda kalır ([docs/DESIGN_V12.md](docs/DESIGN_V12.md)).
  - 28 görev ve örnekler CI'da `-O3` ile derlenip yorumlayıcıyla bayt bayt karşılaştırılır; fark testleri Linux, macOS ve Windows'ta çalışır, Linux'ta AddressSanitizer/UBSan altında.
- **YZ belleği:** `ahsare quantize --bits 4|8` gerçek Hugging Face modellerini grup başına ölçekli tamsayıya çevirir. TinyLlama-1.1B 2.2 GB'tan 808 MB'a iner, perplexity 3.43'ten 3.52'ye çıkar. Model belleğe eşlenir; int8 KV önbelleği ve gruplu sorgu dikkati vardır.
- **Dürüst sınırlar:**
  - Alfa sürümüdür; paket kaydı ve veritabanı yoktur.
  - `--jit` (tüm programı derleyen JIT) yalnız tamsayı/mantıksal programları derler; yorumlayıcının kendi makine kodu sayı, liste, kayıt ve çağrıları kapsar, metin ve sözlük işini yorumlayıcıya bırakır.
  - CUDA kaynağı hiç GPU'da çalıştırılmadı.
  - 1.58-bit nicemleme yalnız buna göre eğitilmiş (BitNet tarzı) modellerde anlamlıdır.

  Ayrıntılar aşağıda ve [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md) içinde.

## General-Purpose Language Examples

* **`examples/fib_native.ahs`** — Recursive Fibonacci + prime counter compiling to native `-O3 -g` C99 (`./fib_native` prints `fib(10) = 55, primes(<50) = 15`), plus `ahsare trace`.
* **`examples/finance_units.ahs`** — Compile-time dimensional analysis (`Meter / Second`, `USD`) and `secret(...)` checks.
* **`examples/showcase/`** — The language in one place: a program written the Python way with a proved function, its `.py` twin, and a tool script against `ahsare mcp --demo` ([README](examples/showcase/README.md)).
* **`examples/contracts.ahs`** — `requires` / `ensures` / `example` lines; `ahsare test` and `ahsare prove` read them.
* **`examples/word_freq.ahs`** — Word-frequency analyzer using `Map`/`List`, `serde_json` encoding, and the built-in `tensor_t158_bench(4, 64, 128)`.
* **`examples/ffn_t158.ahs`** — Standalone 3-line kernel DSL (supported by every backend):
```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```
* **`examples/mlp_sparse.ahs`** — An `f32` kernel with an `sp24` weight. The reference evaluator runs it; `ahsare kernel-check` prints that the C99/WGSL/CUDA backends do not support it.

Kernel details: `@tile(N)` accepts 16/32/64/128/256 and affects the C99 and CUDA output only (the WGSL shader uses a fixed workgroup size of 64). Activations are exactly what the source says (identity when none is written; `relu`, `silu`, `gelu`, `tanh`, `sigmoid`, `softmax` are supported). `f16` tensors are computed in 32-bit float.

---

## Commands and What They Actually Do

```bash
# Build once, then use the binary (or prefix with `cargo run --release -p ahsare-cli --`)
cargo build --release -p ahsare-cli
```

| Command | Behaviour |
| :--- | :--- |
| `ahsare run [--jit\|--require-jit] [--no-return-value] <file.ahs>` | Runs a program. The interpreter starts at once; a program that runs for a while is built in the background (C through `clang`) and kept, and from then on the built program answers with the same output ([docs/DESIGN_V14.md](docs/DESIGN_V14.md)). The interpreter itself turns loops and functions that run often into machine code, with no C compiler on the machine ([docs/DESIGN_V18.md](docs/DESIGN_V18.md); `AHSARE_JIT=0` turns that off). `--interp`: the interpreter only (`AHSARE_NATIVE=0` for every run). `--native`: build now, then run the built program and nothing else. `--jit`: the Cranelift JIT (see below). `--no-return-value` leaves out the `Return value: ...` line. Words after the file are the program's own arguments (`sys.argv`), and its standard input is `input()` / `sys.stdin`. A file named `.py` is read by Python's rules ([docs/DESIGN_V25.md](docs/DESIGN_V25.md)). |
| `ahsare cache [clear]` | Shows (or empties) the built programs `ahsare run` keeps. |
| `ahsare check <file.ahs> [--json] [--native] [--max-errors N] [--since old.json] [--save-report new.json]` | Checks types, units, secrets and capabilities without running the program (see below). |
| `ahsare test <file.ahs> [--json] [--seed N] [--calls N] [--steps N]` | Evaluates the `example` lines of a program and looks for an input that breaks a function's `ensures` line or stops it, among inputs its `requires` lines allow; prints the smallest one found as a call. Exit 0 only when nothing failed. `run` and `build` take `--no-contracts` to leave the contract lines out. |
| `ahsare prove <file.ahs> [--json] [--strict] [--faults] [--fix] [--seed N] [--calls N] [--steps N]` | Proves the `requires` / `ensures` lines and the loop lines (`invariant`, `decreases`) of every function for every input, or prints the call that breaks one; what is neither proved nor broken is tested and reported as open. Exit status 0 exactly when nothing failed (`--strict`: and nothing is open). `ahsare run` and `ahsare build` leave out the checks of proved lines; `--all-checks` keeps them. `--faults` plants small faults in every proved function and lists those no line notices, each with a call that shows the difference; `--fix` also writes the `example` lines that notice them into the file. |
| `ahsare skill [language\|proving\|errors]`, `ahsare skill --install <dir>` | Prints the skill page for models that write Ahsare (or one of its three reference pages), or writes the folder to `<dir>/ahsare/`. |
| `ahsare verify <file.ahs> --cases cases.json [--engine interpreter\|native] [--timeout-ms N] [--since old.json] [--save-report new.json]` | Checks, then runs every case in a fresh directory under a time limit and compares stdout, stderr and exit code; one JSON record, exit 0 only when every case passed. |
| `ahsare rule dedup <examples.json> [--decision d.json] [--emit DIR]` | A deduplication rule from examples and decisions: the candidate rules the examples allow, the shortest input that settles each open decision, and from a decision the program, its `verify` cases and an explanation (see below). |
| `ahsare build <file.ahs> -o <out>` | Compiles to a standalone native binary through C99 and `clang -O3 -g`. |
| `ahsare fmt <file.ahs> [--write]` / `ahsare repl` / `ahsare trace <file.ahs>` | Canonical formatter, interactive REPL, and a run with a call tree and per-call timing. |
| `ahsare profile` | Prints the execution limits every engine enforces. |
| `ahsare guide` | Prints the one-page language reference ([docs/QUICK_REFERENCE.md](docs/QUICK_REFERENCE.md)): one runnable program and a Python-to-Ahsare table. |
| `ahsare pkg init\|add\|tree\|lock` | Local path packages: an `ahsare.toml` manifest and an `ahsare.lock` with content hashes. |
| `ahsare tokenize <tokenizer.json> "text"` | Encodes text with a Hugging Face `tokenizer.json` and shows the IDs, pieces and round trip. |
| `ahsare kernel-check <file.ahs>` | Verifies symbolic shapes, lowers to the IR and prints a **per-backend support list** (reference / C99 / WGSL / CUDA), plus a heuristic token estimate, compared with PyTorch only when the kernel computes the reference FFN. |
| `ahsare gpu-emit <file.ahs> --target wgsl\|cuda [-o out]` | Emits WGSL or CUDA source (ternary `t158`, 1-2 projections only). The CUDA wrapper `launch_ahsare_cuda_<name>` returns an `int` error code. |
| `ahsare run --interp --gpu-matmul FILE` | Run interpreter matrix products on a compatible GPU in f32. Reports the adapter and successful product count on stderr. |
| `ahsare gpu-bench [--batch N] [--dim N] [--hidden N] [--require-gpu]` | Reports the adapter class. Default mode permits software execution. `--require-gpu` or `AHSARE_REQUIRE_GPU=1` accepts only driver-reported integrated or discrete GPUs. Runs the very shader `gpu-emit` produces on a real `wgpu` device and checks the output against the CPU reference. Reports host dispatch-latency percentiles (20 warmup + 50 timed), on-device time from GPU timestamp queries when the adapter supports them, and one-off upload / shader-compile / readback costs separately. Device limits are checked before allocation and device errors are returned, not aborted on. |
| `ahsare bench [--batch N] [--dim N] [--hidden N] [--rank N] [--iters N]` | One **synthetic, single-threaded FFN workload**. Prints the host CPU, warns on debug builds, reports avg/p50/min per engine. Error columns compare against FP32 on **random** weights, so they say nothing about real model quality. The low-rank row is the optimal rank-r truncation of the same dense weights (its reconstruction error is printed). The bare-metal C99 row runs the harness's own synthetic weights in a separate process: timing only, accuracy columns are `n/a`, and its real output is verified against the IR reference evaluator. |
| `ahsare quantize <file\|dir\|index.json\|--demo> [-o out.ahsq] [--group-size N] [--preserve-sensitive]` | Writes a real persistent `.ahsq` file (temp file, read back and verified, then atomically renamed). Only 2-D float tensors are quantized; every other tensor, including all integer/bool dtypes (all 13 SafeTensors dtypes are parsed), is preserved verbatim. Prints an estimated peak RAM and, on Linux, the OS-measured process peak RSS. The parser enforces the SafeTensors layout rules (contiguous, fully covering, no overlap, no duplicate keys, string-to-string metadata) and rejects NaN/Inf weights. |
| `ahsare inspect <model.ahsq>` | Inspects a checksum-verified `.ahsq` file. |
| `ahsare infer [--demo\|<model.ahsq>] [--tokens N] [--group-size G]` | Runs a Transformer over integer token IDs. `--demo` is a tiny **randomly initialised** model: it demonstrates the pipeline, not model quality. |
| `ahsare sysinfo` | Reports host CPU SIMD, `wgpu` adapter and C99 toolchain. |
| `ahsare mcp` | Starts the stdio MCP server (see [SECURITY.md](SECURITY.md) for its limits). |
| `ahsare run --tools <tools.json> [--sandbox] [--plan <file>\|--apply <file>] <file.ahs>` | Runs a tool script: `tool("server.name", {..})` calls the tools of the MCP servers in the tools file. |
| `ahsare tools [<tools.json>] [words...]` | Lists those tools as one-line signatures; `--guide` prints one screen on writing a tool script. |
| `ahsare mcp --tools <tools.json>` | Starts the gateway: two tools (`ahsare_tools`, `ahsare_run`) in place of every tool behind it. `ahsare mcp --demo` is a small made-up server to try it with. |
| `ahsare version [--json]` | Prints the version and git commit; `--json` adds the check and verify report versions, the engines available on this machine and the limits. |

```bash
cargo run --release -p ahsare-cli -- kernel-check examples/mlp_sparse.ahs
cargo run --release -p ahsare-cli -- gpu-bench --batch 8 --dim 256 --hidden 512
cargo run --release -p ahsare-cli -- bench --iters 100
cargo run --release -p ahsare-cli -- quantize --demo -o demo.ahsq
cargo run --release -p ahsare-cli -- inspect demo.ahsq
```

### `run` vs `build`: what each path supports

| Feature | `ahsare run` (interpreter) | `ahsare build` (native) |
|---|---|---|
| Int / Float / Bool / String arithmetic, checked Int overflow and division | yes | yes |
| Lists, maps, models, comprehensions, slicing, multiple assignment | yes | yes |
| Standard library (`len`, `sorted`, `counts`, `zip`, string methods, ...) | yes | yes |
| `json_encode` / `json_decode` / `json_decode_exact` (RFC 8259 numbers; Floats keep their type through JSON) | yes | yes |
| Units of measure (`12.5 USD`, `Meter/Second`) | yes | yes |
| Unicode `upper()` / `lower()` | yes | yes (same pinned tables) |
| `secret` / `gizli` values | yes | no: rejected with the source line |
| `view` / `route` declarations | yes | no: rejected with the source line |
| `file_read` / `file_write` | yes | yes |
| `table_*`, `tensor_t158_bench` built-ins | yes | no: rejected with the source line |
| Python's file and command-line built-ins (`open`, `sys.argv`, `input()`, `sys.stdin`) | yes | no: `ahsare run` keeps such a program on the interpreter |
| `tool(...)` calls (tool scripts) | yes | no: rejected by name |
| `try` / `except` / `raise` (`dene` / `yakala` / `fırlat`) | yes | yes (setjmp unwinding, leak-checked) |
| `import "file"` / `al "file"` modules (`fn` and `model` declarations) | yes | yes |
| Call depth / loop iterations |  1000 / 10000000 |  1000 / 10000000 (same messages) |

A rejected program prints the line and the feature, e.g. ``error: line 16: native compilation does not yet support `secret` values; run this program with `ahsare run` (interpreter)``. CI checks the table:
- `scripts/native_equivalence.py` builds every benchmark task and example with `-O3` and runs both paths. Both must exit with status 0 and print byte-identical stdout.
- The same script runs nine failing programs. Each must print its expected output and stop with its expected `error:` line on both paths, so two paths failing the same wrong way do not pass.
- Output is compared as bytes: a CRLF and an LF are different outputs.
- A difference, a signal, a timeout or a build failure fails the check.
- The differential tests in `crates/ahsare-lang/src/aot_dyn_tests.rs` run under AddressSanitizer/UBSan on Linux.

`ahsare run` also prints the entry function's non-Unit return value (`Return value: ...`) unless `--no-return-value` is given; a native binary never does.

### Inspect and change a single Ahsare function (alpha.14 development branch)

`ahsare context shop.ahs free 512` returns the checked signature, contracts and nearby calls within 512 bytes. `ahsare delta shop.ahs free 'premium&amount>=500' 300` previews a change to one comparison. Pass `--apply REV` to write it with undo enabled. See [the worked example and measurement method](docs/FUNCTION_CONTEXT.md).

### `ahsare check --json` (for editors and AI agents)

`ahsare check file.ahs --json` statically checks a program without running it and prints a versioned JSON report: `ok`, `diagnostics[]` (`kind` such as `parse`, `secret_leak`, `dimension_mismatch`, `capability`, `unknown_symbol`, plus an `id` per instance, `phase`, `symbol`, `line`, `message`, `help`), up to three independent errors with cascades suppressed, warnings for nested `it` and misspelt assignments, whether the check was `complete` or `truncated`, the declared functions/models/globals with their types, and the execution limits. `--native` adds whether `ahsare build` can compile it (a quick check generates no code). `--since old.json` prints a diff against a full report saved with `--save-report` (replaced atomically): `new`, `first_seen` (missed by a baseline that was cut short), `closed`, `unknown` (not rechecked, never counted as closed) and `ambiguous` (a repeated diagnostic whose count changed; its copies are not counted as closed). `report_id` names the findings and `source_id` the source text, imports included. A diff, another file's report or an older report version is refused. It exits non-zero when there are errors. The language as implemented is described in [docs/SPECIFICATION.md](docs/SPECIFICATION.md); every example there is run by the test suite.

### Hugging Face checkpoints and text (`quantize <hf_dir>`, `infer --prompt`)

- **Importing a checkpoint:** `ahsare quantize <hf_dir> -o model.ahsq` reads a Hugging Face `LlamaForCausalLM` / `MistralForCausalLM` directory: `config.json` plus `model.safetensors` or a sharded index. During import it:
  - transposes the projections to this project's `[in, out]` layout;
  - reorders the q/k rows from HF's `rotate_half` RoPE pairs to the runner's interleaved pairs;
  - handles tied embeddings;
  - embeds the config, so `infer` needs no flags.
- **Memory while importing:** shards are memory-mapped, and only the tensor being quantized is widened to `f32`.
- **Precision:** embeddings, the LM head and norms stay full precision for HF directories. `--int8-embeddings` still applies.
- **Refused checkpoints:** attention/MLP biases, RoPE scaling, non-SiLU activations, other architectures and pre-quantized checkpoints are refused, and the error names the field.
- **Text in, text out:** `ahsare infer model.ahsq --tokenizer tokenizer.json --prompt "text" [--tokens N]` prints the prompt IDs, the generated IDs and the decoded text. `ahsare tokenize tokenizer.json "text"` shows the IDs, pieces and round trip.
  - Supported tokenizers are BPE `tokenizer.json` files of two kinds:
    - byte-level (GPT-2 / Llama-3 splits);
    - SentencePiece-style (Metaspace `▁`, byte fallback).
  - Added/special tokens and the BOS/EOS post-processor are supported.
  - Unigram tokenizers, other split patterns and unknown normalizers are refused.
- **Measured on a real checkpoint (TinyLlama-1.1B-Chat-v1.0, BF16, 2.2 GB; one x86 laptop, 16 threads):**
  - **Import:** the import is exact. Ahsare kept every weight in 16 bits, and its logits were compared with an independent numpy transcription of the HF Llama forward pass on 13 positions. Max logit difference was 1.1e-4 (logits up to 20); cosine was 0.9999999; top-1 matched on 13 of 13.
  - **Text:** `infer --tokenizer --prompt "The capital of France is"` continues with " Paris.".
  - **Speed and memory:** 16-bit perplexity on a 146-token Wikipedia-style passage is 3.43, at 7.8 tokens/s. Peak RSS is 2.1 GiB, mostly shared, memory-mapped file pages.
  - **Tokenizer:** the real `tokenizer.json` round-trips English, Turkish and emoji exactly. "Hello world" encodes to `[1, 15043, 3186]`.
  - **1.58-bit is not usable on a real model:** post-training ternary quantization (no calibration, no retraining) makes the model unusable, so it needs quantization-aware training, as BitNet does.

    | Variant | File | Perplexity | Top-1 vs 16-bit | Speed |
    |---|---|---|---|---|
    | 16-bit (no quantization) | 2.2 GB | 3.43 | 100% | 7.8 tok/s |
    | 1.58-bit per tensor | 505 MB | 60,756 | 0% | 33.6 tok/s |
    | 1.58-bit, groups of 64 | 565 MB | 53,700 | 0% | 4.0 tok/s |
    | 1.58-bit + int8 embeddings | 374 MB | 52,423 | 0% | 33.6 tok/s |

    The 1.58-bit runs are fast and small but produce no usable text. Groups of 64 used to run at 0.2 tok/s; a 16-entry lookup per block, as T-MAC does, made it 20× faster.
- **How it is verified on synthetic checkpoints (in the test suite):**
  - Runners built from the HF layout give the same logits, to 1e-4, as runners built from the original layout. Checked for MHA, GQA, tied embeddings, shards, BF16 and F16.
  - The imported runner matches an independent `f64` transcription of the HF Llama forward pass (`rotate_half`, `repeat_kv`) to 1e-4.
  - A transpose-only import without the reordering differs by more than 1e-3, so this check can fail.
- **Not yet verified:**
  - Only one real checkpoint has been measured (above), and none at 7B scale.
  - Generation is greedy and does not stop at EOS.

### JIT (`ahsare run --jit`)

`ahsare run --jit file.ahs` compiles the program in-process with Cranelift, with no C compiler needed.
- **Covered programs:** integer and boolean values, functions (including recursion), `if`/`while`/`for`, arithmetic, comparisons, `abs`/`min`/`max`, and `print` of these values with string interpolation.
- **Fallback:** anything else (floats, strings as values, lists, maps, models, stdlib calls) is reported in one stderr line and the program runs on the interpreter.
- **Matching the interpreter:** the JIT keeps the interpreter's results, error messages, overflow checks, call-depth limit (1000) and loop limit (10,000,000 iterations), which both C backends enforce too (`ahsare profile`).
- **Which engine ran:** every `--jit` run prints `ahsare: backend requested=jit actual=...` to stderr, and `--require-jit` turns a fallback into an error.
- **Verification:**
  - every eligible benchmark/example program is compared with the interpreter (stdout, stderr, exit code);
  - 40 targeted tests in the language crate and 11 CLI tests, including the limits one step before and at the boundary (the unit tests run with a small profile, 64 frames and 1000000 iterations, so they stay fast);
  - 1,500 random generated programs.
- **Speed:** `fib(27)` takes 0.6 s on the interpreter and about 2 ms with `--jit`, compilation (0.5 ms) included.
- **Options:** `AHSARE_JIT_TIMING=1` prints compile and run time. `cargo build -p ahsare-cli --no-default-features` builds without Cranelift.
- **Platforms:** tested on Linux x86_64. macOS and Windows run the test suite in CI.

### 4-bit and 8-bit weights (`quantize --bits 4|8`)

`ahsare quantize <model> --bits 8` or `--bits 4` stores each projection as 8-bit or 4-bit integers with one scale per group of 32 columns (`--group-size N` changes the group size).
- **How the scales are chosen:** 8-bit uses absmax. 4-bit tries 19 candidate scales per group and keeps the least-squares best, as llama.cpp does.
- **Storage:** the scales are F16, and the integers sit next to them as ordinary `.ahsq` tensors, so the file format did not change. Inference reads them in place from the memory-mapped file.
- **Kernels:** on x86-64 with AVX2/FMA/F16C, the kernels widen 8 weights per step. Each row's scales are decoded once with `vcvtph2ps` and four rows share each output load/store. Other CPUs use a portable kernel; a test checks that both give the same result.

**Measured on TinyLlama-1.1B-Chat** (same 146-token passage and laptop as above; perplexity and top-1 agreement are against the 16-bit model):

| Weights | File | Peak RSS (`infer`) | Perplexity | Top-1 vs 16-bit | Speed |
|---|---|---|---|---|---|
| 16-bit (BF16) | 2.20 GB | 2.07 GiB | 3.43 | 100% | 7.8 tok/s |
| 8-bit | 1.31 GB | 1.24 GiB | 3.43 | 99.3% | 12.6 tok/s |
| 4-bit | 808 MB | 792 MiB | 3.52 | 86.9% | 10.2 tok/s |
| 4-bit + `--int8-embeddings` | 677 MB | 668 MiB | 3.51 | 87.6% | — |
| 1.58-bit (for comparison) | 505 MB | — | 60,756 | 0% | 33.6 tok/s |

- **Quality:** 8-bit is indistinguishable from 16-bit. 4-bit costs 2.6% perplexity.
- **Memory:** the 4-bit + int8-embedding model needs a third of the memory: 668 MiB peak, of which 13 MiB is private and the rest shared file pages.
- **Text:** every 4/8-bit variant completes "The capital of France is" with " Paris.".
- **Speed:** reading fewer bytes makes 8-bit and 4-bit faster than 16-bit. On one 2048×5632 projection, 8-bit runs at 0.60 ms, 4-bit at 0.91 ms and BF16 at 1.22 ms.
- **Group size:** groups of 64 give a slightly smaller file (777 MB) at perplexity 3.60.
- **Limits:**
  - These numbers come from one model, one passage and one machine; it is not a benchmark suite.
  - 4-bit needs an even column count and an even group size.
  - Inference is single-threaded.

### Inference memory (`ahsare infer`)

The `.ahsq` runner keeps the model small in memory, not only on disk:
- **Memory-mapped by default:** `ahsare infer` maps the `.ahsq` file instead of reading it into private memory (`--no-mmap` reads it). The checksum is still verified.
  - The weights live in the OS page cache, so every process running the same model shares one copy.
  - For a file on disk, the OS can drop those pages under memory pressure and re-read them later.
  - The file must not be rewritten in place while it is in use. `ahsare quantize` replaces files atomically, which is safe.
- **One copy of the weights:** the loaded model multiplies straight from the file image. Ternary layers (2 bits per weight) and preserved `F32`/`F16`/`BF16` embedding tables and LM heads are views into it; only the small norm vectors are decoded. A 16-bit table is never widened to `f32`.
- **int8 embedding table and LM head:** `ahsare quantize --preserve-sensitive --int8-embeddings` stores both as int8 with one `f32` scale per token. The runner multiplies from those bytes directly.
  - Size: a quarter of `f32`, half of `F16`/`BF16`. These two tensors are often the largest part of a small model.
  - Measured on a synthetic model (4 layers, dim 512, vocab 32000, 8 query and 2 key/value heads):
    - the `.ahsq` file fell from 128 MiB to 34 MiB;
    - `ahsare infer` peak RSS fell from 132 MiB to 39 MiB;
    - the generated tokens were unchanged.
  - On the random-weight demo model, against the same model with 32-bit tables:
    - worst logit cosine 0.998, same top-1 at 27 of 32 positions;
    - `infer --demo --int8-embeddings` gives KL 0.00245 against FP32, versus 0.00243 without int8.
  - This is not a quality claim for real models.
- **Grouped-query attention (GQA):** models whose config has fewer key/value heads than query heads (`ahsare.num_kv_heads`) run with only the key/value heads cached. The KV cache is `num_heads / num_kv_heads` times smaller.
  - This is arithmetic, not a measurement. With a Llama-3-8B-like layout (32 layers, 32 query heads, 8 key/value heads, head size 128), an `f32` cache needs 256 KiB per position instead of 1 MiB. At 8192 positions that is 2 GiB instead of 8 GiB, or about 0.5 GiB with `--kv int8`.
  - The cached path is tested against an independent full-sequence reference at 8/2, 8/1 and 4/2 heads.
- **KV cache:** it grows with the positions actually generated instead of being preallocated for `max_seq_len`. `--kv int8` stores keys and values as int8 with one scale per position and head, about 4x smaller than `f32` for real head sizes.

`ahsare infer model.ahsq --kv int8` prints the file, weight and KV-cache bytes and the peak RSS measured by the OS.

Measured on a synthetic 128 MiB `.ahsq` file: 4 layers, dim 512, vocab 32000, embedding and LM head kept in `f32`. Running `ahsare infer` on it:
- The peak RSS fell from 260 MiB to 133 MiB, about the size of the file.
- The generated tokens were unchanged.
- The earlier version held the file image and a parsed copy of the weights at the same time.
- With the file memory-mapped (on btrfs), the process's private memory after generation is 0.6 MiB, against 128.6 MiB with `--no-mmap`. The weights sit in 132 MiB of shared, mapped file pages instead.
- Total RSS is the same in both modes, because verifying the checksum reads the whole file once.

int8 KV accuracy is measured only on the random-weight demo model, which has nearly flat logits (test `int8_kv_cache_is_four_times_smaller_and_tracks_f32_logits`). Over 64 positions it gives:
- worst logit cosine 0.998 against the `f32` cache;
- the same top-1 token at 60 of 64 positions.

This is not a quality claim for real models.

### How to read numbers

* **Storage:** ternary weights `{-1, 0, +1}` carry `log2(3) ≈ 1.585` bits of information, but `BitMat158` stores them at **2 bits per weight** (4 per byte). "1.58-bit" is the information content, not the on-disk size. The `16x` figure is the weight-storage reduction **versus FP32 weights only** (about `8x` vs FP16); it is not a whole-model or peak-process memory reduction (scales, preserved tensors and conversion RSS are extra).
* **Timings, speedups and cosine/error numbers** printed by `bench`, `gpu-bench`, `quantize` and `infer --demo` are valid only for the machine, build profile and shape they were measured on, and the accuracy columns use random weights. They are **not** general properties of Ahsare; the numbers this README quotes name the model, passage and machine they come from. Run the commands on your own hardware.
* **Token counts:** `bench`, `kernel-check` and the MCP verify tool print a heuristic estimate, not a real tokenizer count. They compare it with PyTorch only for a kernel that computes the reference FFN (rms → w1 → silu → w2); any other kernel gets no savings figure. The difference is signed: the FFN DSL is shorter than a low-level Triton/bit-packing reference but **longer** than a concise high-level PyTorch FFN, and that overhead is printed as a negative saving.
* **Token benchmark (real tokenizers):** [bench/tokens/RESULTS.md](bench/tokens/RESULTS.md) compares the same 28 small programs in Ahsare, Python, JavaScript, Rust and C with tiktoken's `o200k_base` and `cl100k_base`. Every solution is executed and must print the expected output, and CI checks that the file is current. Ahsare solves all 28 tasks and needs 0.69x Python's tokens, 0.54x JavaScript's, 0.48x Rust's and 0.29x C's (`o200k_base` totals). It is shorter than Python in all 28 tasks, by a margin that depends on the task, and the report lists every task a language cannot express.
* **Agent pilot:** [docs/AGENT_PILOT.md](docs/AGENT_PILOT.md) reports 48 agent sessions (6 tasks × 4 arms × 2 repeats) with hidden acceptance cases. Every session in every arm succeeded and none claimed a false pass, so the tasks were too easy to separate the arms by success. For an agent, Ahsare was **not** cheaper than Python: with a short reference it cost about 3% more tokens per task, and with the full guide about 21% more. No agent used the rule tool.

---

## Try in 60 Seconds

The installer supports **`linux-x86_64` and `macos-arm64`**; each release also has a Windows `.exe` to download by hand from [**GitHub Releases**](https://github.com/ocop0909/ahsare/releases/latest). Other platforms build from source. The Linux binary needs glibc 2.17 or newer.

Safer path (download, inspect, then run):
```bash
curl -fsSLo install.sh https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh
less install.sh          # read it first
bash install.sh
ahsare version
```
Shortcut (executes a remote script without inspection; only if you trust the source):
```bash
curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh | bash
```
The installer verifies the SHA-256 checksum, smoke-tests the new binary, installs atomically and keeps the previous binary as `ahsare.previous`. `AHSARE_VERSION=core-v0.4.0-alpha.14` pins a tag and `AHSARE_INSTALL_DIR` sets the destination. Release artifacts carry GitHub build-provenance attestations (`gh attestation verify <file> --repo ocop0909/ahsare`).

Build from source:
```bash
cargo install --git https://github.com/ocop0909/ahsare ahsare-cli
# or, inside a checkout, run the same checks CI runs:
RUSTFLAGS="-D warnings" cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
```

---

## Limitations / What Is Not Claimed

- **Not a finished language.** No package registry (only local path packages) and no web UI framework. The whole-program JIT of `--jit` covers only integer/bool programs; the interpreter's own machine code covers numbers, lists, records and calls and hands text and map work back to the interpreter. There is no studio/IDE, no P2P/mesh, no quantum or TEE support, no autodiff, no database and no CRDT. [docs/VISION.md](docs/VISION.md) is a long-term vision, not a feature list; [docs/SPECIFICATION.md](docs/SPECIFICATION.md) describes the language as implemented today (its examples are run by the test suite).
- **`verify_shapes` is a shape check, not a proof of correct numerics.**
- **AOT coverage:** `ahsare build` does not compile `secret` values, `view`/`route` declarations, `tool(...)` calls, Python's file and command-line built-ins or the `table_*`/tensor built-ins (these run on the interpreter, also under `ahsare run`). `ahsare run` leaves a program that calls `file_write` to the interpreter; `ahsare build` and `ahsare run --native` compile it. Native binaries stop at the interpreter's limits (call depth 1000, 10000000 iterations per loop) with the same messages; a runtime error in a native binary prints `error: ...` after the output produced so far.
- **`secret` and `uses` are compile-time checks** of this interpreter. No cryptographic memory pinning or wiping exists.
- **GPU/CUDA:** the WGSL path runs on real devices through `wgpu`. The CUDA emitter produces source only; it is syntax-checked with clang's CUDA front end in tests but has **never been compiled with `nvcc` or run on a GPU** in this repository. C99/WGSL/CUDA support only packed ternary `t158` weights with 1-2 projections.
- **Ternary quantization is naive:** post-training absmean ternarisation has no calibration or fine-tuning. Only one public checkpoint (TinyLlama-1.1B, above) has been evaluated; the demo's metrics come from random weights.
- **1.58-bit needs a model trained for it:** importing a real Llama checkpoint is exact in 16 bits (TinyLlama-1.1B, above). Ternary post-training quantization of that model is not usable (perplexity 3.43 → over 50,000), so 1.58-bit only pays off with quantization-aware-trained (BitNet-style) weights. For existing models, use `--bits 8` (no measurable loss) or `--bits 4` (+2.6% perplexity, a third of the memory). There is no GGUF import ([ROADMAP.md](ROADMAP.md)).
- **Testing limits:** CI runs tests on Linux/macOS/Windows with warnings as errors, clippy with warnings as errors, `cargo audit` and CLI smoke runs. There are deterministic fuzz-style tests, but no coverage-guided fuzzing and no miri. The NEON code path is not exercised by local x86 development, and CUDA is not executed anywhere. For the current test status see the CI badge or run `cargo test --workspace`.
- **Why GitHub shows `Rust 100%`:** `.ahs` is not in GitHub's Linguist dictionary.

---

## Workspace Crates (`9` Crates)

| Crate | Purpose |
| :--- | :--- |
| `ahsare-ast` | Canonical IR/AST nodes, De Bruijn indexing, capabilities, dimensional vectors |
| `ahsare-lang` | Lexer, parser (with the Python spellings), static unit/secret/capability checker, interpreter with in-process machine code (Cranelift), contract lines and `prove`, C99 `-O3 -g` AOT, tracer, formatter |
| `ahsare-matrix` | `DenseMatF32`, `BitMat158` (`AVX2 vpshufb` / `NEON vqtbl1q_s8`), 2:4 sparse, low-rank, fused L1 FFN |
| `ahsare-ai-dsl` | Tensor kernel parser, symbolic shape check, lowering to `TensorIr`, reference evaluator, C99 codegen, token metrics |
| `ahsare-gpu` | `wgpu` WGSL execution + benchmark runner, CUDA `.cu` source emitter |
| `ahsare-safetensors` | SafeTensors reader, sharded `index.json` quantizer, persistent `.ahsq`, small Transformer inference demo |
| `ahsare-mcp` | Resource-bounded, path-sandboxed JSON-RPC 2.0 `stdio` MCP server |
| `ahsare-cli` | The `ahsare` binary (`run`, `check`, `test`, `prove`, `verify`, `rule`, `build`, `cache`, `tools`, `trace`, `fmt`, `repl`, `profile`, `guide`, `skill`, `pkg`, `tokenize`, `kernel-check`, `gpu-emit`, `gpu-bench`, `sysinfo`, `infer`, `quantize`, `inspect`, `bench`, `mcp`, `version`) |
| `ahsare-web` | The interpreter and the static checker as an import-free WebAssembly module for the browser (`scripts/build_web.sh`) |

---

## License & Security
- **License:** [Apache-2.0](LICENSE) (declared in [Cargo.toml](Cargo.toml)) · **Security:** [SECURITY.md](SECURITY.md) · **Guide:** [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md) · **Roadmap:** [ROADMAP.md](ROADMAP.md)
