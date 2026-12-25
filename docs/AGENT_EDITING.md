# Ahsare 0.4: `look` for source code, and `edit`

> **Türkçe özet:** Bir ajanın okuduğu ve yazdığı metnin çoğu programın kendisi değil: kodun içinde yer aramak ve dosya değiştirmek.
> - `ahsare look src ad`: tanımın tamamı ve onu kullanan her satır, tek çağrıda. `ahsare look src "bir kaç söz"`: sözlerin geçtiği yer, yoksa en yakın fonksiyonlar.
> - `ahsare edit`: bütün dosyalardaki bütün değişiklikler tek çağrıda; yalnız yeni olan yazılır, uymayan değişiklik adıyla söylenir.
> - Ölçümler aşağıda, kaybettiklerimiz de içinde.

In development for 0.4.0-alpha.14.

## Why

We read what coding agents wrote and read in our own sessions. Of the characters they wrote, 56% stood in scripts given to `python3` on the command line; 86% of those scripts changed files, and only a third of their text was new: the rest repeated old lines so that the place could be found, or was the frame of the script. Of the command output they read, 85% came from `sed -n` and `grep`: looking for a place in the code. Shorter syntax for programs touches neither.

## `ahsare look` for source

- `ahsare look src/cart.py`: the definitions of a file with their lines; a short file whole.
- `ahsare look src total Cart.add`: these definitions whole with their comments, the values of the constants in them, and every line that uses them with the function it stands in. Uses in tests are counted, not printed. `a|b` asks for both.
- `ahsare look src "exceeds the maximum"`: the lines that say this, each in its function; else the lines that say all of these words; else the functions nearest to them (BM25 over name, comment and body).
- `ahsare look src`: the names of the files, when there are more than twelve source files.

Nothing is parsed and nothing is indexed beforehand: a definition is found by the line it begins on and ends where a line closes it at its own depth. That is how formatted code in 23 kinds of files is written; packed code is passed by.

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

## Two earlier editing trials

Each arm made three attempts on each of six tasks. Costs include failed attempts. The intervals cover the middle 90% of cost changes on resampling. These runs precede the standalone function summaries and guarded changes in [function context](FUNCTION_CONTEXT.md).

| Trial | Plain passed | With skill passed | Input tokens | Output tokens | Cost change | 90% interval |
|---|---:|---:|---:|---:|---:|---:|
| Libraries | 12/18 | 12/18 | +29.6% | −12.5% | +6.8% | +0.7% to +13.0% |
| Mixed | 18/18 | 17/18 | +24.0% | −6.3% | −7.4% | −15.6% to +1.5% |

The skill lost the first comparison. The second includes both savings and a small increase and one fewer passing attempt. The fresh tasks are still pending.

## Not done

- One model, short jobs, no conversation of hours. An agent has to know the commands: `ahsare skill --install .claude/skills`.
- `edit` reads only Python before it writes; for other languages the agent's own build says what is wrong.
- Whether everything that was not meant to change still does the same is not checked yet.
