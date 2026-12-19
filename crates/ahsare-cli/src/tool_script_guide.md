# Ahsare tool scripts

A script calls tools as functions and prints the answer. Only what it prints comes back, so loop, filter and add up in the script and print little. Write it as you would write Python (`def`, `None`, `f"{x}"`, `range`, `len`, `.append`, `sorted(xs, key=lambda x: ..)`, default arguments); what differs is below.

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

- `Int / Int` cuts toward zero: `float(a) / b` divides. `and` / `or` give `true` or `false`, not one of their sides.
- JSON null is `None`, also written `()`. A map's keys are text, and a missing key is an error: `m.get("k")`, `m.get("k", 0)`, or `m["k"] else default`. Counting: `n[k] = n.get(k, 0) + 1`. A map is walked in the order of its keys.
- A slice end past the list is an error: `xs[0:min(n, len(xs))]`. Single quotes are raw text: write `"\n"`, not `'\n'`.
- A name first set inside a loop or an `if` block ends with that block: give it a first value before the block when it is needed after.
- A function that calls `tool` is written `def name(a) uses Tools:`. A function is not a value (a `lambda` only as `key=` and in `map` / `filter`); no classes, no imports but `math` and `json`.
- Shorter forms: `xs where it["n"] > 0`, `xs by -it["total"]` (sorted by a key), `xs.sum`, a line that is only a value prints it.
- A loop that calls a tool once per element needs nothing special: its reads are asked for several at a time. Write the plain `for` loop.
- A line that is only `tool(..)` prints nothing: write `print(tool(..))` or give the result a name. To see what a tool returns, print one element (`print(rows[0])`), not the whole list.
- A script has no files and no network: `tool` is its only way out. A tool name or argument name that does not exist is reported before anything runs.
