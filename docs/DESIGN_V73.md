# Ahsare 0.4: where a line of output came from

> **Türkçe özet:** Bir betik `total 115.0` yazıyor ama 130 olmalıydı. Alışılmış yol araya `print` satırları koyup yeniden çalıştırmak, sonra bir daha koymaktır. `ahsare why betik.py` tek seferde söyler: o satırı hangi satırlar, hangi değerlerle, hangi koşulun altında üretti; veri hangi dosyadan geldi.
> - `ahsare why betik.py` son çıktı satırını, `--of "metin"` o metni taşıyan satırı açıklar. Program hata verdiyse hatanın nedenini açıklar.
> - Program bunun için yeniden çalıştırılır, ama hiçbir dosyaya dokunmaz (plan gibi).
> - En yakın 16 satır gösterilir, `--all` hepsini gösterir.
> - **Sınanması:** alışkanlık koleksiyonundaki programlar bu izlemeyle de aynı çıktıyı verir.

First released in 0.4.0-alpha.10.

## Why

A wrong number has a history, and the usual way to read it is to add `print` lines, run, look, move them, run again. For a model each round is a turn and a page of tokens. The run itself knew the answer.

```text
$ ahsare why report.py
total 115.0
 line 33: print("total", total)
  line 31: total += amount   -> total = 115.0   (2 times: 100, 115.0)
   line 30: for name, amount in cart.items:   -> amount = 15.0   (2 times: 100, 15.0)
    line 28: cart.add(row["name"], price(row) * row["qty"])   -> cart = Cart(items=[('a', 100), ('c', 15.0)], count=2)   (the last of 2)
     because of line 25: if row["status"] != "paid":   (2 of 3 times)
     line 11: return p   -> gives 5.0   (2 times: 100, 5.0)
      line 10: p = p * 0.5   -> p = 5.0
       because of line 9: if row.get("sale"):   (1 of 2 times)
```

One reading shows both suspects: a row was left out, and a price was halved.

| Command | Explains |
| --- | --- |
| `ahsare why <program>` | the last line it printed, or the error it stopped with |
| `ahsare why --of "text" <program>` | the last line that holds the text |
| `--all` | the whole chain, not the nearest 16 rows |
| `--commands` | lets the program start other programs, on the real disk |

`<program>` is a file, `-c "..."`, `-` or `py ..`.

## How

After the program is read and checked, a note is put before and after each statement of it (`mark` in `why.rs`): what it read, what it gave a name, which condition it stood under. While it runs the notes form a graph from each value to those it was made of. Calls connect arguments to parameters and `return` to the line that called. A change made through one name of an object (`xs.append(v)` inside a function) is found from its others. A line after `if x: continue` stands under that condition too.

The answer walks back from the line asked about and joins the notes of one source line into one row: how often it counted, the first and last values, how often the condition let it through.

The run is a plan (docs/DESIGN_V68.md): the program sees its own changes to files, the disk none. A program that starts others needs `--commands`.

## Checked

Every program of `bench/habits` that does not read the clock or the keyboard prints with the notes what it prints without them (`v73_tests.rs`).

## Limits

- One statement is one note: which part of a long line mattered is not told. A comprehension is one statement.
- An object is one thing: a row about `cart` appears for a question about `cart.count` too.
- Helpers and the library are not looked into; what they were given and gave back is.
- 3,000,000 notes are taken for one run, and a noted run is slower: for a program with long loops ask on a smaller input.
