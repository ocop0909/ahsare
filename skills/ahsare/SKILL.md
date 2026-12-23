---
name: ahsare
description: See what data files, logs and folders hold in one call before writing a script (`ahsare look`), run Python scripts with the `ahsare` binary, undo what a script did to files, or write and prove programs in Ahsare's own language (.ahs files).
license: Apache-2.0
---

# Ahsare

Before a script that works on files, one call instead of `ls`, `head` and test scripts:

```text
ahsare look TASK.md data/ app.log
```

It prints short files whole, and of every table, JSON file and log each column or key with its kinds, ranges and counts, and the odd rows with their places. It has read every row: do not look at the data a second time.

Write plain Python and run it with `ahsare` where you would use `python3`:

```text
ahsare job.py [arguments]
ahsare py - <<'EOF'
print(7 / 2)
EOF
```

Nothing has to be read first. If Ahsare lacks something, it names it, or hands the script to `python3` and says so. An error prints the values on its line, so do not add `print` lines to find them.

Only when you need it:

- `ahsare undo`: takes back what the last run did to files. `ahsare plan job.py`: shows the changes and makes none.
- `ahsare resume job.py`: after a script failed half-way and was mended, finished commands do not run again.
- An `.ahs` file, `ahsare check` or `ahsare prove`: read `ahsare skill language` first.
