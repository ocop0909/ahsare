---
name: ahsare
description: Find code and change many files in one call each (`ahsare look`, `ahsare edit`), see what data files, logs and folders hold, run Python scripts, undo what a script did, or write and prove .ahs programs.
license: Apache-2.0
---

# Ahsare

`ahsare look`, instead of `ls`, `head`, `grep` and reading files:

- `ahsare look TASK.md data/ app.log`: short files whole; of tables, JSON and logs every column with kinds, ranges, odd rows. Every row was read.
- `ahsare look [PATH ..] NAME ..`: these definitions whole, and every use.
- `ahsare look [PATH ..] "some words"`: the functions nearest to words the code would use.

Do not open the same place again.

`ahsare edit`: all changes of all files in one call.

```text
ahsare edit <<'E'
@ src/shop.py Cart.total   file, and definition if any
s/off/rate/g               inside a line, as sed
- for item in items:       a line to take out; a unique part will do
- ...                      all lines up to the next one named
- return sum
+     return total(items)  put there instead, indented as in the file
= n = 0                    a line that stays; `+` goes after it
+     m = 1
@ src/new.py
+ X = 1
E
```

Never repeat code that stays. What does not fit is named: send only that again. Do not reread the result.

`ahsare job.py` or `ahsare py - <<'EOF'` runs plain Python; an error prints the values on its line. `ahsare undo` takes back what the last run did to files. For `.ahs` files read `ahsare skill language` first.
