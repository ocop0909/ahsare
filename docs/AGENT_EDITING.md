# Ahsare 0.4: `look` for source code, and `edit`

> **Türkçe özet:** Bir ajanın okuduğu ve yazdığı metnin çoğu programın kendisi değil: kodun içinde yer aramak ve dosya değiştirmek.
> - `ahsare look src ad`: tanımın tamamı ve onu kullanan her satır, tek çağrıda. `ahsare look src "bir kaç söz"`: sözlerin geçtiği yer, yoksa en yakın fonksiyonlar.
> - `ahsare edit`: bütün dosyalardaki bütün değişiklikler tek çağrıda; yalnız yeni olan yazılır, uymayan değişiklik adıyla söylenir.
> - Ölçümler aşağıda, kaybettiklerimiz de içinde.

In development for 0.4.0-alpha.14.

[Guarded Python edits](GUARDED_EDITS.md#english) · [Denetimli Python düzenlemeleri](GUARDED_EDITS.md#türkçe)

## Why

We read what coding agents wrote and read in our own sessions. Of the characters they wrote, 56% stood in scripts given to `python3` on the command line; 86% of those scripts changed files, and only a third of their text was new: the rest repeated old lines so that the place could be found, or was the frame of the script. Of the command output they read, 85% came from `sed -n` and `grep`: looking for a place in the code. Shorter syntax for programs touches neither.

## `ahsare look` for source

- `ahsare look src/cart.py`: the definitions of a file with their lines; a short file whole.
- `ahsare look src total Cart.add`: these definitions whole with their comments, the values of the constants in them, and every line that uses them with the function it stands in. Uses in tests are counted, not printed. `a|b` asks for both.
- `ahsare look src "exceeds the maximum"`: the lines that say this, each in its function; else the lines that say all of these words; else the functions nearest to them (BM25 over name, comment and body).
- `ahsare look src`: the names of the files, when there are more than twelve source files.

Nothing is parsed and nothing is indexed beforehand: a definition is found by the line it begins on and ends where a line closes it at its own depth. That is how formatted code in 23 kinds of files is written; packed code is passed by.

## Searching with an issue report

```sh
ahsare look --bytes 4000 --issue src/cart.py < issue.txt
```

Name one source file and send the report on standard input. Ahsare considers identifiers, the title, quoted lines and traceback frames naming this file. It opens only the supplied path. Output contains disjoint ranges of whole lines with their locations. The default 4,000-byte limit includes headers. This mode does not page with `--from`. See [the field test](../bench/field/README.md) for search and repair results.

Tek bir kaynak dosyası belirtin ve hata raporunu standart girdiden gönderin. Ahsare kod adlarını, başlığı, alıntılanan satırları ve bu dosyayla eşleşen hata izlerini kullanır. Yalnızca belirtilen dosyayı açar. Konumlarıyla birlikte tam satırlar döner. Varsayılan 4.000 baytlık sınıra başlıklar dahildir. Bu kipte `--from` kullanılamaz. [Saha deneyinde](../bench/field/README_TR.md) arama ve onarım ayrı ölçülür.

## `ahsare edit`

```text
ahsare edit <<'E'
@ src/shop.py Cart.total   file, and definition if any
s/off/rate/g               inside a line, as sed
- for item in items:       a line to take out; a unique part will do
- ...                      all lines up to the next one named
- return sum
+     return total(items)  put there instead
= n = 0                    a line that stays; `+` goes after it
+     m = 1
E
```

A change is done only when its place is plain: a line that is there twice, or lines that do not follow each other, are named, and the rest is done. A Python file that could be read before and could not be afterwards is not written. When the head of a function changes, the places that call it are named. `ahsare undo` takes an edit back.

### Pack an approved change / Onaylanan değişikliği kısaltma

```sh
ahsare edit --pack src/cart.py < approved.py > change.txt
```

With a local approved version, this prints an edit for one contiguous change in a UTF-8 file. Insertions, deletions and replacements can each span up to 32 old and 32 new lines. For an insertion it keeps the preceding line as an anchor, or the first line for an insertion at the top. It can include up to 32 lines of context. Ambiguous anchors, changes to the final newline and edits that cannot reproduce the requested bytes are rejected. The source stays untouched. Review the edit and check the source is unchanged before applying with `ahsare edit < change.txt`. [The first field preview](../bench/field/preview/README.md) only supports equal line counts.

Yerel onaylı sürümü verdiğinizde komut UTF-8 dosyadaki tek bir değişiklik bölgesi için düzenleme üretir. Satır ekleme, silme ve değiştirme işlemlerinde eski ve yeni bölüm ayrı ayrı en fazla 32 satır olabilir. Ekleme için önceki satırı, dosyanın başına eklerken ilk satırı konum belirteci olarak kullanır. En fazla 32 satır bağlam ekler. Birden çok yerle eşleşen konumlar, dosya sonundaki satır sonu işaretini değiştiren istekler ve istenen içeriği birebir üretemeyen düzenlemeler reddedilir. Kaynak değişmez. Düzenlemeyi inceleyin ve kaynağın aynı kaldığını denetledikten sonra `ahsare edit < change.txt` ile uygulayın. [İlk saha ön sürümü](../bench/field/preview/README.md) yalnız satır sayısını koruyan değişiklikleri destekler.

## Three editing trials

Each arm made three attempts on each of six tasks. Pass counts below come from the original run logs. Costs include failed attempts. The intervals cover the middle 90% of cost changes on resampling. These Python and JavaScript tasks exercise source search and editing. The [function summaries](FUNCTION_CONTEXT.md) are measured separately on Ahsare programs.

| Trial | Plain passed | With skill passed | Input tokens | Output tokens | Cost change | 90% interval |
|---|---:|---:|---:|---:|---:|---:|
| Libraries | 12/18 | 12/18 | +29.6% | −12.5% | +6.8% | +0.7% to +13.0% |
| Mixed | 18/18 | 17/18 | +24.0% | −6.3% | −7.4% | −15.6% to +1.5% |
| Fresh | 18/18 | 18/18 | +16.3% | −11.4% | −3.3% | −9.5% to +2.8% |

The skill lost the first comparison. The second includes both savings and a small increase and one fewer passing attempt. On the fresh set both arms passed all checks. More input outweighed the smaller output. Including cache reads, total tokens rose 15.9%. No trial establishes a reliable reduction in end-to-end cost.

### Rechecking saved solutions

On 25 December we reran the repository checks on temporary copies of all 72 saved solutions from Libraries and Mixed. Both arms passed 18/18 on each set in that replay. The original Libraries log marked all attempts on `strict` and `long` as failures. The saved JSON now flags those attempts as passed, despite retaining the original failure messages. Mixed still records one failed `level` attempt in the skill arm. We cannot establish that the saved files and checks are identical to the ones at the time of scoring. Keep the original outcomes separate from the replay. The reported spend is unchanged. The cost command reads the recorded `ok` flags without rerunning checks.

### Fresh set, 25 December 2026

[Reproduction](../bench/edit/README.md) uses six previously held-out tasks, three attempts per task and arm, a shuffled order and up to eight workers. Claude Code identified the model as `claude-sonnet-5-6`. Both arms used the same task prompts and allowed tools. The treatment added the skill page and the GitHub-built binary at `5784444`. Intervals use 2,000 paired resamples within each task. They capture run variation on these six tasks only.

| Metric across 18 runs | Plain | Ahsare |
|---|---:|---:|
| Uncached input | 166 | 188 |
| Cache creation | 388,419 | 371,125 |
| Cache reads | 1,967,282 | 2,368,299 |
| Output | 35,753 | 31,687 |
| Total tokens | 2,391,620 | 2,771,299 |
| Model turns | 86 | 95 |
| Estimated USD | 2.1083 | 2.0386 |
| Mean seconds | 18.6 | 26.1 |

The largest regression was directory depth filtering. Mean cost there rose from $0.1243 to $0.1457. One treatment attempt took 146.2 seconds. It remains in all totals. The skill arm made more cache reads but wrote fewer tokens and created fewer cache entries by token count. The reported cost estimate and the raw token count therefore moved in different directions.

### Exploratory repeat with a shorter skill

We shortened the instructions after seeing the fresh trial, then reran both arms on the same six tasks with the same binary. The instructions sent to the model fell from 353 to 162 tokens with cl100k_base and from 341 to 157 with o200k_base. These are measurements of the prompt text using two reference tokenizers. The agent totals below come from Claude Code's own usage fields.

| Metric across 18 runs | Plain | Short skill |
|---|---:|---:|
| Passed | 18 | 18 |
| Uncached input | 162 | 166 |
| Cache creation | 382,702 | 356,804 |
| Cache reads | 1,884,648 | 1,954,692 |
| Output | 33,017 | 31,011 |
| Total tokens | 2,300,529 | 2,342,673 |
| Model turns | 82 | 84 |
| Estimated USD | 2.0498 | 1.9331 |

| Mean USD per attempt | Plain | Short skill |
|---|---:|---:|
| Assertion messages | 0.0936 | 0.0826 |
| Replacement limits | 0.1327 | 0.1061 |
| Directory depth | 0.1200 | 0.1313 |
| Recursive comparison | 0.1010 | 0.1063 |
| Cookie priority | 0.1313 | 0.1229 |
| Archive size | 0.1046 | 0.0952 |

Cost fell 5.7% relative to this repeat's baseline (middle 90% of paired resamples, −10.3% to −0.8%). Output fell 6.1%, input rose 1.9% and total tokens rose 1.8%. Directory depth and recursive comparison cost more. The tasks informed the revision, so this is exploratory. The before/after comparison does not isolate a causal effect of the shorter instructions. Test on unseen tasks before extrapolating. The byte limit and JSDoc fix below came after the measured binary.

### Changes prompted by the trial

Two attempted edits used a comment returned by `look` as an anchor. The named method's edit range excluded that comment. A comment-only block anchored with `= * text` can now address the adjacent JSDoc of a JS or TS method. Ordinary replacements keep their original scope.

`ahsare look --bytes 1024 src/ parse` caps the returned text in UTF-8 bytes. If a final `--from N` appears, insert it after the budget to continue on the next report line. Each call recomputes the report. Keep inputs unchanged between calls. If the first line including any continuation marker cannot fit, `E_BUDGET` reports a sufficient size. The cap covers stdout. It does not bound computation, stderr or a complete session.

## Not done

- One model, short jobs, no conversation of hours. An agent has to know the commands: `ahsare skill --install .claude/skills`.
- `edit` reads only Python before it writes; for other languages the agent's own build says what is wrong.
- Whether everything that was not meant to change still does the same is not checked yet.
