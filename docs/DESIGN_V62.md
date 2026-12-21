# Ahsare 0.4: a `.py` loop's name keeps its last value

> **Türkçe özet:** `.py` dosyalarında döngü değişkeni artık Python'daki gibi döngüden sonra son değerini taşıyor. Önceden `i = 5`, ardından `for i in range(3)` yazılınca döngüden sonra `i` sessizce 5 kalıyordu; aynı adla iki döngü, parametreyle aynı adlı döngü değişkeni ve döngüden sonra okunan değişken de yanlış sayı veriyordu. Ayrıca betikte de bulunan bir adı fonksiyon kendi içinde atadığında artık Python'daki gibi fonksiyonun kendi değişkeni sayılıyor (`global` satırı yoksa). 400 rastgele döngü programında Python'dan farklı çıktı 267'den 7'ye indi; kalan 7'si yalnızca hata mesajının yazımında ayrılıyor. Depodaki 378 program eskisiyle aynı, hız değişmedi. Sınır: Ahsare'nin kendi `.ahs` dosyalarında döngü değişkeni yine döngüye ait.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

In Python a loop's name is the one name of its function (or of the script): after `for i in range(3):`, `i` is 2. In Ahsare a loop's name belongs to the loop. A `.py` file read by Python's rules already handed a loop's name on after the loop when the loop's name was new, but not when the program used that name anywhere else. Then the read after the loop met the older name and printed its value without a word:

```python
i = 5
for i in range(3):
    pass
print(i)        # Python 2, Ahsare printed 5
```

The same happened for two loops over one name, a loop over a parameter's name, a loop inside a loop over the same name, and a name read after a loop in a function when the script also had that name (it read the script's). These are the kinds of wrong numbers a model cannot see from the program.

## What

- `habit_loopvar.rs`, run on a `.py` program after its loops are written back: in each function and in the script, a loop's name that is also a loop's name a second time, is set another way, is a parameter, or is read anywhere outside that loop gets a hidden name of its own, and the loop's first line gives the program's name the element: `for __loop_i_1 in xs:` with `i = __loop_i_1`. Names beginning with `__` and `_` are left alone.
- `keep_block_names` (`habit_lift.rs`, a name set in a block and read after it lives to the end of its function) now also keeps a name the script has: in Python a function that sets a name has its own, unless a `global` line gives it the script's (a `var` here, still left alone). Before, such a function read the script's value after the block (`t = 10` in the script, `t = 1` inside an `if` in the function, `return t` gave 10). A test in `v24_tests.rs` that pinned the old answer now expects Python's.
- A `.py` file with no function of its own now goes through `keep_block_names` too; before, `for i in range(2): pass` then `print(i)` stopped with an unknown symbol in a script without a `def`.

## Measured

Interpreter, median of 7 interleaved runs, ms, main before / after: ten sweep programs (classes, Dijkstra, text counting, memo tables, comprehensions) within 1 to 3 ms of each other. The hidden name costs one plain store per pass, only in loops whose name is shared.

## Checked

- 400 random loop programs (loops over a name set before, a second loop over it, nested loops over one name, parameters, functions reading after a loop, names the script shares): Python's output in 393; the 7 others stop with an error in both, the wording differs (`%` of a text and a number). Main before this: 267 differ.
- Every `.py` and `.ahs` program of the repository (378) prints the same as before.
- `bench/habits`: 191 of 192 the same as Python, as before; library tests of ahsare-lang pass, new tests in `v62_tests.rs` (and an Ahsare program keeps its own loop names).
