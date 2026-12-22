# Four things in one folder

What 0.4.0-alpha.10 adds, in two small programs: Python spellings that run as written, machine code with nothing to install, a function proved for every input, and a server's tools as functions.

> **Türkçe özet:** Bu klasör 0.4.0-alpha.10'un dört yeniliğini iki küçük programda gösterir. `showcase.ahs` Python gibi yazılmıştır ve olduğu gibi çalışır; `showcase.py` aynı programın Python'un çalıştırdığı halidir (yalnızca iki koşul satırı eksik) ve hem `python3` hem `ahsare run` ile aynı çıktıyı verir. `ahsare` programı Python'dan yaklaşık 14 kat hızlı çalıştırır (ölçüm aşağıda), `ahsare prove` `slot` fonksiyonunu her girdi için kanıtlar. `shop_report.ahs` bir araç betiğidir: on bir araç çağrısını tek programda yapar, sınırlar `tools.json` içindedir.

## 1. Written as in Python, and it runs

[`showcase.ahs`](showcase.ahs) uses `def`, `True`, `range`, f-strings, `sorted(.., key=lambda ..)` and a conditional expression. [`showcase.py`](showcase.py) is the same text without the two contract lines and the two type notes of `slot`, so Python runs it. Both print [`expected.txt`](expected.txt): a count of primes, the most common gaps between neighbouring primes, and a small Mandelbrot set.

```bash
ahsare run examples/showcase/showcase.ahs
python3 examples/showcase/showcase.py
ahsare run examples/showcase/showcase.py
```

The last line runs the Python file itself: a file named `.py` is read by Python's rules where the two languages differ (`7 / 2` is `3.5` there), and it prints the same.

## 2. Fast, with nothing to install

The `ahsare` binary turns the hot loops into machine code while the program runs. No `clang`, no option.

| | Whole run |
| :--- | ---: |
| `python3 showcase.py` (CPython 3.13.18) | 931 ms |
| `ahsare run showcase.ahs` | 66 ms |
| the same with machine code switched off (`AHSARE_JIT=0`) | 514 ms |

Median wall time of 15 runs (9 for the last row) on one Linux x86-64 machine, with a Linux file built the way the release workflow builds the published one, `AHSARE_NATIVE=0` so that `clang` plays no part. Another machine gives other times.

`ahsare run showcase.py` takes 67 ms. The [release notes](../../docs/releases/0.4.0-alpha.10.md) time single Python spellings one by one, and name the ones that are still slower than Python, such as method calls on a `class` object.

## 3. Proved for every input

`slot` picks the place in `counts` that a gap is counted in. Its two lines say what it needs and what it gives back:

```text
def slot(gap: Int, last: Int) -> Int:
    requires last >= 0
    ensures result >= 0 and result <= last
```

```text
$ ahsare prove examples/showcase/showcase.ahs
function  proved  slot: for every Int gap, last that meets `requires`
                  ensures result >= 0 and result <= last  (line 7)
                  no such input stops it with an error
1 proved, 0 failed, 0 open
```

So `counts[slot(n - largest, 30)] += 1` can never write outside the list, for any gap, and `ahsare run` does not spend time checking a line that is proved. Change `return last` to `return last + 1` and the run stops at the first call that breaks the line, with the values:

```text
error: Guarantee broken: `slot` ensures result >= 0 and result <= last (line 7); here result = 31, last = 30
   = here, in `slot`: last = 30, gap = 34
   = called from line 62: `counts[slot(n - largest, 30)] += 1`, where
         largest = 1327
         n = 1361
```

(Shortened: the report also shows the source line and `counts`.)

## 4. A server's tools as functions

[`shop_report.ahs`](shop_report.ahs) asks an MCP server for the customers of one city and for each customer's orders, and prints the three with the highest paid total. A model writes this once instead of making eleven tool calls and reading eleven results. [`tools.json`](tools.json) names the server (here the demo server the `ahsare` binary carries) and the limit of 60 calls for one run.

```text
$ cd examples/showcase
$ ahsare tools tools.json
shop.add_note {customer: String, text: String}  # CHANGES. Writes a note on a customer. ...
shop.list_customers {city?: String}  # Lists the customers, optionally of one city. ...
...
$ ahsare run --tools tools.json shop_report.ahs
Pelin A: 3 paid orders, 1315.00
Deniz B: 3 paid orders, 1260.50
Ada A: 1 paid orders, 886.00
9 customers in Izmir
planned, NOT carried out: 1 change(s)
1. shop.add_note {"customer":"C10","text":"top customer of the quarter"}
write the plan with `--plan <file>` and carry it out with `--apply <file>`, or run with `--writes allow`
tools: 11 tool calls, up to 8 reads at a time, 0.0 s
```

- The loop is a plain `for`: its reads are sent up to eight at a time.
- `add_note` changes something, so the first run only plans it.
- With `"max_calls": 5` in `tools.json` the run stops at the sixth call and says so.
- `ahsare run --tools tools.json --record shop.tape shop_report.ahs`, then `ahsare run --replay shop.tape shop_report.ahs`: the second run prints the same and starts no server.
