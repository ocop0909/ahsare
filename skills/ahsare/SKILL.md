---
name: ahsare
description: Find code, edit files, summarize data, run Python and verify Ahsare programs.
license: Apache-2.0
---

# Ahsare

Batch related queries. `ahsare look [PATH ...] NAME ...` shows definitions and uses. Quote a phrase for nearby functions. Paths alone summarize files, tables and logs.

Send changes together. Use unique anchors, keep indentation and omit unchanged code.

```sh
ahsare edit <<'E'
@ shop.py Cart.total
s/fee/rate/g
- old line
+     return price * rate
@ other.py
= kept line
+ next_line()
E
```

`- ...` between deletions removes the intervening lines. Retry only rejected changes. Use ordinary tools when cheaper.

`ahsare job.py` runs Python. `ahsare undo` restores files. For .ahs use `ahsare skill language`.
