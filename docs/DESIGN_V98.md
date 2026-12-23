# V98: what Ahsare lacks does not cost a turn

First released in 0.4.0-alpha.13.

> **Türkçe özet**
>
> - V97'den sonra altı işlik deney tekrarlandı: "Python yaz, `ahsare` ile çalıştır" denen ajan Python'dan %12,5 pahalı (önce %56), kılavuzu okuyan ajan %51 pahalı.
> - Kalan farkın görünen sebebi tek tek eksikler. Artık bir Python programı Ahsare'de olmayan bir şey kullanırsa ve makinede Python varsa program ona devredilir; bir satırla söylenir. Python yoksa eskisi gibi hata verir.
> - Yalnızca güvenliyse: program başlamadıysa, ya da başlayıp hiçbir dosyaya dokunmadıysa, komut çalıştırmadıysa.
> - Beceri sayfası 10 KB'tan yaklaşık 1 KB'a indi.

## What was measured

Six jobs, three times each, one model, all 54 answers right (V97's build):

| told | turns | tokens written | tokens read | cost | against Python |
|---|---|---|---|---|---|
| Python | 4.8 | 2,128 | 119,578 | $0.103 | |
| "write Python, run it with `ahsare`" | 5.9 | 2,739 | 152,419 | $0.116 | +12.5% (V96: +56%) |
| Ahsare with its skill page | 5.6 | 2,521 | 178,635 | $0.155 | +51% (V96: +49%) |

The page cost more than it gave in every one of the six jobs. What was left in the second row
was one thing after another that the program met and Ahsare has not: `os.link`,
`zip(.., strict=True)`, `stat.filemode`, `io.StringIO` under a `csv.writer`.

## Handing over

A plain run of a Python program that stops for something Ahsare may lack is run by the
machine's Python instead, from its start, with the same arguments, folder and standard input.
One line on the error stream says so and names what it was:

```text
ahsare: run by python3 instead; Ahsare stopped at line 4: `os.link` is not in Ahsare's library; ..
```

It happens only when the first attempt left no trace:

- the program was refused before its first line ran, or
- it ran, and by the journal that `ahsare undo` keeps it changed no file and started no
  program, and it wrote nothing to the error stream. Its output is held until it ends, so
  none of it was shown.

A mistake of the program stays Ahsare's to tell: a name nobody gave a value (found before
anything runs), a missing key, an index out of bounds, an error the program raises.

Not handed over: `plan`, `atomic`, `resume`, `why`, `check`, `--sandbox`, tool runs, `--interp`,
`--native`, `--jit`, an `.ahs` program. `AHSARE_PYTHON=0` turns it off, `AHSARE_PYTHON=<program>`
names the Python. `ahsare undo` knows nothing of what Python did.

Every comparison with CPython in `bench/` and every test sets `AHSARE_PYTHON=0`: what Ahsare
lacks must be counted there, not hidden.

## The skill page

`ahsare skill` is about 1 KB: write Python, run it with `ahsare`. What it held before (working
order, `prove`, what differs in `.ahs` files) is `ahsare skill language`.
