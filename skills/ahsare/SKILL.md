---
name: ahsare
description: Run Python scripts with the `ahsare` binary, undo what a script did to files, or write and prove programs in Ahsare's own language (.ahs files).
license: Apache-2.0
---

# Ahsare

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
