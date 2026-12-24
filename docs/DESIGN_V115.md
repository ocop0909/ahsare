# Ahsare 0.4: the short forms, taught and mended

> **Türkçe özet:** Elle yazılan Ahsare Python'dan %31 kısa, modelin yazdığı ise kısa değildi: kılavuz kısa biçimlerin çoğunu öğretmiyordu.
> - `ahsare guide --short`: yalnız kısa biçimler, kılavuzun onda biri.
> - `for ps: it.x = 0` artık listeyi değiştiriyor; önceden uyarı vermeden hiçbir şey yapmıyordu.
> - `f(n) =` altında satırlar yazılabiliyor; son satır fonksiyonun verdiği değer.
> - `.ahs` dosyasında `split(" ", 2)` ve `replace(a, b, 1)` çalışıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

The token benchmark compares programs written by hand in the language's own idiom. Programs a
model writes from the one-page guide were about as long as their Python (DESIGN_V13), because
the guide shows few of the short forms. A page that shows only those was given to a model for
ten tasks, one answer each, no tools. The programs were shorter, and three of ten were wrong.
Two of the three were faults of the language, the third a trap in it. They are mended here.

## What changed

- **A loop that changes its element changes the list**: `for ps: it.x += 1`, `for p in ps:
  mark(p)`, `for ps where it.x > 9: it.x = 0`, `for row in grid: row.push(0)`. The loop variable
  was a copy and the change was lost without a word. Programs with classes had this already
  (`habit_lift::write_back_loops`); now every program has. Only loops that change their variable
  are rewritten: the functions that change a parameter are found first. A loop over anything
  but a variable, a field or an element of one (`for p in ps by it.x`) still walks copies.
- **A block after `=` may hold statements** before its value or case list.
- **`split(sep, n)` and `replace(a, b, n)`** in an `.ahs` file. The helpers were there only for
  Python's rules, and the program stopped with `unknown symbol __py_split`.
- **A block after `=` without a value at its end** gives nothing: it is there for what it does.
- **What a model writes first runs**: `e for e in staff where e.hours > 40` and `for e in staff by
  -e.hours` (the loop's name for `it`), `for i, (a, b) in enumerate(rows)`, `Item(*row)`,
  `line.strip` and the other checks of a text without `()`, `c.isascii()`.
- **`r"\d+"`** is a text without escapes and `{..}`, as in Python; it was an error.
- **`(xs[k // 2] + xs[n // 2]) / 2.0`**: after `//` in an open bracket, a rest that closes the
  bracket is no comment. The line was cut off there.
- **`secret` is a name** unless a bracket follows: `secret = encrypt(..)` was an error.
- **`ahsare guide --short`** prints the page. A test runs its every line.

## Measured

One answer per task, no tools, Claude Sonnet; source counted with `o200k_base`, output as billed
(thinking included). Right means the exact output.

| Tasks, none seen before | Python: source, output, right | Ahsare with the short page |
| :--- | :--- | :--- |
| 10, first page | 2,148, 3,243, 10/10 | 1,679, 4,364, 7/10 |
| 12, first page, faults above partly mended | 2,021, 3,014, 11/12 | 1,828, 5,978, 11/12 |
| the same 12, page that says "Python runs, write straight away" | 2,025, 3,246, 12/12 | 1,882, 2,884, 8/12 |
| 12 harder, that page, faults mended, run 1 | 2,489, 3,730, 12/12 | 2,485, 4,364, 8/12 |
| the same, run 2 | 2,504, 3,998, 12/12 | 2,387, 3,728, 8/12 |

**A model does not save tokens by writing `.ahs`.** On new tasks its programs are 0 to 10% shorter
than its Python, thinking about an unknown language takes that back, and more of them fail. The
31% of the token benchmark holds for programs written by hand. An agent's plain Python, run by
Ahsare, stays the better advice; what saves tokens is what the agent does not have to read
(`ahsare look`, DESIGN_V100).

## Not done

`found = ps where ..` followed by `found[0].x = 1` changes the copy, without a warning.
