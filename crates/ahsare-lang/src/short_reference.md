# Ahsare runs Python as you know it, and has shorter forms

Write the program as you would in Python, straight away. Python's spellings all run, so there is nothing to check: use a form below where it comes to mind, Python otherwise. An error names its fix.

```ahsare
"{1 + 1} and {3.14159:.2f}"          # a line that is only a value prints it; "{x}" needs no f
half(x) = x / 2.0                    # one-line function; Int / Int cuts to Int, so use 2.0
grade(s) =                           # guards; the last line is the else
    "A" if s >= 90
    "F"
total(xs) =                          # a longer body: the last line is what it gives
    sum = 0
    for x in xs: sum += x
    sum
model Item(name, price, qty)         # a record
items = [Item("pen",3,2), Item("cup",9,1), Item("bag",40,0)]
for items: "{it.name}: {it.price * it.qty}"    # `it` is the element
for items where it.qty == 0: it.qty = 5        # changes the list; `where`, `by` and `b = a` alone give copies
items.price.max                      # a field of every element: a list
(items.price * items.qty).sum        # element by element; also .sum .min .max .len .sorted
(items where it.price > 5).name.join(", ")
(items by -it.price)[0].name         # sorted by a key; `by [-it.price, it.name]` for two
for i in 1 to 3: i                   # 0..n leaves n out
for word, n in "b a b".split.counts: "{word} {n}"
rows = csv("city,pop\nBonn,3\nRome,4")   # numbers are numbers: rows.pop, it.pop
rows.pop.sum
d = json_decode('{"users":[{"age":30}]}')
d.users[0].age
json_encode({"n": d.users.len})
m = {"a": 1}
m["b"] = (m["b"] else 0) + 5         # `x else y`: y when x fails or the key is missing
for k, v in m: "{k}={v}"             # walked in the order of the keys
[x * x for x in 1 to 5 if x.odd].sum
```
To show something in a function use `print(..)` or a value line in a `fn f(x):` block, which gives its result with `return`. Everything else is as in Python: `if`, `while`, `def`, comprehensions, `sorted`, `try`. `and`/`or` give true or false. Calls without arguments need no `()`: `s.trim.upper`, `s.lines`, `xs.len`.
