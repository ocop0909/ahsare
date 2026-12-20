# Ahsare 0.4, forty-fourth round: a built program no longer copies a list it adds to

> **Türkçe özet:** `ahsare build` ile derlenmiş bir programda `ys.push(ys[i - 1] + 2)` gibi, eklenen değeri aynı listeden okuyan bir ekleme her seferinde listenin tamamını kopyalıyordu: 200.000 elemanlık bir deneme 60,8 sn sürüyordu (yorumlayıcı 0,017 sn). Argümanı hesaplarken alınan fazladan başvurular artık eklemeden önce bırakılıyor; aynı deneme 0,008 sn. İç içe yerler de (`m["a"].push(...)`, `r.v.push(...)`, `g[0].push(...)`) 2,1 ila 2,5 sn yerine 4 ms.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

A sweep of programs written the way models write them (a longest-common-subsequence table, a breadth-first search, a character parser, sorting records) found built programs far slower than the interpreter on one pattern: a list changed in place with an argument read from the same list. `ys.push(ys[i - 1] + 2)` took 60.8 s for 200,000 elements built, 0.017 s interpreted; the longest-common-subsequence table (`cur.push(max(prev[j], cur[j - 1]))`) took 2.8 s built, 0.12 s interpreted.

The cause is in the C the dynamic path writes (`aot_dyn.rs`). A statement that changes a list is never "calm", so every value read in it holds a reference of its own: reading `ys[i - 1]` first takes a reference to `ys`. Those references were released only when the statement's C block closed, after the change. So at the change the list had two owners, and `ahs_mm_push` copied it whole, as copy on write requires, on every call.

## What changed

- After the arguments of `push`, `append`, `pop`, `insert`, `remove`, `sort` or `reverse` are worked out, every temporary taken on the way that none of the arguments names is released at once (and left holding Unit, so the release at the end of the block does nothing). In a statement that is not calm every value is owned, so nothing borrows from them.
- Slots registered on the root stack inside a `try` are left as they were.

## Measured

Built with clang 18 on the cloud machine:

| Program | before | after | interpreter |
| :--- | ---: | ---: | ---: |
| `ys.push(ys[i - 1] + 2)` and two others, 200,000 elements | 60.8 s | 0.008 s | 0.017 s |
| `m["a"].push(len(m["a"]))`, 50,000 times | 2.4 s | 0.004 s | |
| `r.v.push(r.v[i - 1] + 1)` (a record's list), 50,000 times | 2.5 s | 0.004 s | |
| `g[0].push(g[0][i - 1] + 1)`, 50,000 times | 2.2 s | 0.004 s | |
| longest common subsequence of two 1,200-character texts (with the text positions of round forty-three) | 2.8 s | 0.067 s | 0.12 s |

## Checked

- `scripts/native_equivalence.py`: 54 programs matched (the 2 others use what `build` refuses, as before).
- 150 random programs that change lists held in a name, a map, a record and a nested list with arguments read from the same or another of them, inside loops, `if`, `pop`/`push` pairs and `try`/`except` blocks that fail halfway: built and interpreted printed the same. 40 of them built with AddressSanitizer, UndefinedBehaviorSanitizer and leak detection ran clean, as did the four timing programs.
- The `aot` lang tests (30) and `run_native_cli` (14) passed.
