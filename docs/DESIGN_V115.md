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
- **`secret` is a name** unless a bracket follows: `secret = encrypt(..)` was an error.
- **`ahsare guide --short`** prints the page. A test runs its every line.

## Not done

`found = ps where ..` followed by `found[0].x = 1` changes the copy, without a warning.
