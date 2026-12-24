# Ahsare 0.4: counting words faster than Python

> **Türkçe özet:** Kelime sayan programlar (`d[w] = d.get(w, 0) + 1`) artık Python'dan hızlı.
> - 200 dosyada 6 milyon kelime sayan `bench/parallel/wc.py` 652 ms'den 514 ms'ye indi (Python 550).
> - Bir listeyi ya da sözlüğü yerinde değiştirmeden önce "bunu başka tutan var mı" sorusu artık kilitli bir işlem yerine iki düz okumayla soruluyor. Sözlük ve liste değiştiren her program bundan yararlanıyor.
> - Yeni kelime de hata yolu kurulmadan yerinde ekleniyor. `split()` ASCII metinde baytları tarıyor. Tek başına tutulan bir listeyi gezen döngü öğeleri kopyalamıyor, alıyor.
> - Yolda bir hata düzeldi: `Counter` ve `defaultdict` üzerinde `get(k, d)` olmayan anahtar için `d` yerine 0 veriyordu.
> - 374 programlık taramada 9 program hızlandı, hiçbiri yavaşlamadı, hiçbir çıktı değişmedi.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Counting words is among the first programs a model writes, and `bench/parallel/wc.py`
(6,000,000 words in 200 files, `d[w] = d.get(w, 0) + 1`) was the one bench program clearly
slower than Python: 652 ms against 550. Of about 1,000 instructions per word, a third went to
one bump of the map: `MapBump` (DESIGN_V46) did the bump in place only for a key the map had;
a new key went through the `else` function, whose failing read built an error (its message
and its match) before `0` was taken. Every bump asked `Arc::get_mut`, then `Arc::make_mut`,
whether the map was shared: each a locked exchange. `split()` decoded every character, and the
loop copied each piece out of the list `split()` gave.

## What changed

- **`may_change` and `to_change` ask with two plain loads.** Whether a list, a map or a record
  has one holder was asked through `Arc::get_mut`, whose locked exchange guards against a weak
  pointer being upgraded meanwhile. The crate makes no weak pointers, and a holder borrowed to
  change cannot be cloned from: `sole` reads the strong count (1) and the weak count (0), then
  an acquire fence for what another thread did with the value before letting go of it. A
  shared value goes on as before (a copy by Ahsare's rules, the one object by Python's).
- **New keys in place.** `MapBump` carries the number the `else` side gives (`miss`), and a key
  the map has not is added with `miss op n` where the read would have failed. Python programs
  keep `m[k] = m.get(k, d) op n` as a call of `get` (the lift to `(m[k] else d) op n` made since
  #54 is gone): `MapBump` knows that form too, and where it steps aside (a key that is
  not text, or a text that begins with the mark byte) the method `get` answers, which gives
  `d` for a key a `Counter` or a `defaultdict` has not. The lift's index read gave the
  `Counter`'s 0 there, and a `defaultdict`'s new value.
- **`split()` of ASCII text** scans bytes for the six ASCII spaces `split_whitespace` knows;
  text with any other byte splits as before. The method table's `split` goes the same way.
- **A loop takes the items of a list only it holds.** `ForInNext` and `ForInMore`, in `vm.rs`
  and in the fast case machine code calls, move an item out of a list of whole values when
  the loop's copy is the list's only holder (`List::take_sole`), instead of copying it and
  dropping the list's copy at the end. A list a name holds too is read as before.

## Numbers

Release build, cloud machine, median of 15 interleaved runs, ms:

| program | before | after | Python 3.13 |
|---|---|---|---|
| `bench/parallel/wc.py` | 652.4 | 514.1 | 550.0 |
| `bench/loops/wordcount.py` | 62.5 | 43.4 | 100.9 |
| `bench/textmap/wordfreq.py` | 52.0 | 44.1 | 70.5 |
| `bench/textmap/groups.py` | 51.3 | 43.8 | 72.9 |
| `bench/pyspeed/keys.py` | 109.8 | 93.6 | 93.3 |
| `bench/pyspeed/dictc.py` | 31.5 | 26.8 | 57.5 |

Built, `wc.py` went from 726 to 707 ms (`get` is now a method call there too).

## Checked

- The 374 bench programs, before against after: no output changed; nine moved, all faster
  (`append.py` 44 to 37 ms, `dict_items.py` 124 to 113 and the six above). With machine code
  off, `mandel.py` runs the same instructions (784.1M against 785.3M).
- 1,500 random programs of `m[k] = m.get(k, d) op n` over dicts, `Counter`s, `defaultdict`s,
  names sharing the map, text and list sources, keys beginning with the mark byte and keys
  that are numbers: none that printed Python's output before prints anything else; 58 that
  did not now do; all 1,500 print Python's. 300 of them built print Python's too.
- 1,400 random Python programs: the same output and full error reports as before, also with
  machine code at every first pass. 600 programs splitting random texts (spaces, tabs, `\x1c`,
  `\xa0`, `\u2003`, accented letters) in `.py` and `.ahs`: the same output. 300 class programs
  with threads, with every comprehension on threads and with machine code at the first pass:
  the same output.
- The `ahsare-lang` library tests and five new ones in `v110_tests.rs`.
