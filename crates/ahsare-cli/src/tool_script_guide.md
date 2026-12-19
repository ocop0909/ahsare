# Ahsare tool scripts

A script calls tools as functions and prints the answer. Only what it prints comes back, so loop, filter and add up in the script and print little. It reads like Python; the differences are below.

```ahsare
# tool("server.name", {"key": value}) gives the tool's result: maps, lists, numbers, text.
customers = tool("shop.list_customers", {"city": "Izmir"})
rows = []
for c in customers:
    # when one call may fail: `call else fallback` (or try: / except e:)
    orders = tool("shop.list_orders", {"customer": c["id"]}) else []
    paid = orders where it["status"] == "paid"         # `it` is the element
    total = [o["total"] for o in paid].sum
    rows.push({"id": c["id"], "name": c["name"], "paid": paid.len, "total": total})
top = (rows by -it["total"])[0..2]                      # sorted by a key, largest first; the first two
for r in top:
    "{r["name"]}: {r["paid"]} paid, {r["total"]:.2f}"   # a line that is only a value prints it
print(rows.len, "customers")
# a tool marked CHANGES is only planned on the first run and gives ()
tool("shop.add_note", {"customer": top[0]["id"], "text": "top customer"})
# output:
# Pelin A: 3 paid, 1315.00
# Deniz B: 3 paid, 1260.50
# 9 customers
```

- Text interpolates without `f`: `"{x} of {n}"`, `"{x:.2f}"`, `"{name:<12}"`. `parts.join(", ")`, `s.split(",")`, `s.lower`, `s.contains("x")`, `s[0..4]`.
- `true`, `false`, `and`, `or`, `not`. There is no `None`: JSON null is `()`, tested with `x == ()`.
- Maps: `m["k"]`, `m["k"] = v`, `m.keys`, `m.contains("k")`, `for k, v in m:`, `[k for k, v in m if v > 1]`. A missing key is an error: write `m["k"] else default`. Counting: `n[k] = (n[k] else 0) + 1`.
- Lists: `xs.push(v)`, `xs.len`, `xs.sum`, `min(xs)`, `max(xs)`, `xs.sorted`, `xs[0..n]` (both ends written; an end past the list is an error, so `xs[0..min(n, xs.len)]`), `x in xs`, `[f(x) for x in xs if cond]`, `xs where it > 0`, `xs by it["key"]`, two keys `xs by [-it["n"], it["id"]]`.
- `for i in 0..n:` counts from 0 to n-1. `Int / Int` cuts toward zero: `float(a) / b` divides. `int("42")`, `str(n)`, `round(x, 2)`.
- A name first set inside a loop or an `if` block ends with that block: give it a first value before the block when it is needed after.
- Functions: `fn name(a, b):` with `return`. One that calls `tool` is written `fn name(a) uses Tools:`. No lambda, no classes, no imports, no default arguments.
- A loop that calls a tool once per element needs nothing special: its reads are asked for several at a time. Write the plain `for` loop.
- A line that is only `tool(..)` prints nothing: write `print(tool(..))` or give the result a name. To see what a tool returns, print one element (`print(rows[0])`), not the whole list.
- A script has no files and no network: `tool` is its only way out. A tool name or argument name that does not exist is reported before anything runs.
