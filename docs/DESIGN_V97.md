# V97: a Python program needs no guide

First released in 0.4.0-alpha.13.

> **Türkçe özet**
>
> - Altı işlik deneyde ajana yalnızca "Python yaz, `ahsare` ile çalıştır" dendi. Bütün işler doğru bitti, ama Python'dan pahalıya: tek bir eksik özellik ajanı 12-25 KB yardım ve 16 KB kılavuz okumaya gönderiyordu.
> - Ajanların takıldığı eksikler kapandı: her yerde çalışan `defaultdict` ve `Counter`, `subprocess.run(.., stdout=dosya)`, `os.readlink`, `os.path.lexists`, `os.scandir`, `filecmp`, `stat`, `__file__`, `with suppress(..)`, `ThreadPoolExecutor`.
> - **Sessiz hata düzeldi:** `if k in d and d[k]` anahtarı `defaultdict`'e, okunmadığı hâlde ekliyordu.
> - `ahsare --help` 12,5 KB yerine yaklaşık 1 KB; tamamı `ahsare help all`. Python dosyasındaki hatalar artık Ahsare'nin kendi yazımını öğretmiyor.

## What was measured

Six jobs (bench/agent), three times each, one model, all 54 answers right:

| told | turns | tokens written | tokens read | cost |
|---|---|---|---|---|
| Python | 4.5 | 2,102 | 113,305 | $0.103 |
| Ahsare with its skill page | 5.2 | 2,460 | 165,511 | $0.153 |
| "write Python, run it with `ahsare`" | 7.3 | 3,446 | 237,797 | $0.161 |

Without the page, four of the six jobs cost 4% to 15% more than with Python, and two cost
about twice as much. In those two the program met something Ahsare lacks, and the agent then
read `--help`, the guide and the skill pages: 25 to 60 KB that stay in its context to the end.
So the price is in what is read after an error, not in the error.

## What changed

- **`defaultdict` and `Counter` anywhere.** They were known by the name they were given
  (`d = defaultdict(list)`), and lost their default in `a, b = defaultdict(int), {}`, in a
  function's parameter, in a list, out of a `return`. A map that goes elsewhere now carries
  its default with it. A map that stays under its name is read as before and builds natively;
  a program whose maps carry their default runs in the interpreter.
- **A silent fault.** `if k in d and d[k]:` put `k` into the map before the line ran. A read
  that may not be reached now puts its default in where it stands, or not at all.
- **The names agents reached for:** `stdout=` and `stderr=` a file, `stdin=` a file,
  `os.readlink`, `os.lstat`, `os.scandir`, `os.path.lexists`, `os.path.samefile`,
  `filecmp.cmp`, `stat.S_ISREG` and its kin, `html.escape`, `__file__`,
  `contextlib.suppress`, `concurrent.futures.ThreadPoolExecutor` (its jobs run one after
  another, so the answers are the same and the time is not shorter).
- **Two faults the test programs met**, both older: `s.add(1, 2)` called the program's own
  function `add` instead of the method when both exist, and `e.name` was read as a part of an
  error in the whole program once one handler said `except .. as e`.
- **`Counter`s are added, taken from each other, and joined by their counts.** `a + b` and
  `a & b` stopped with an error, and `a | b` was a silent fault: it took the counts of `b`
  instead of the larger ones.
- **Errors.** A name `os` has in Python and not here is named with what is there. An error in
  a Python program no longer teaches the spelling of Ahsare's own language.
- **`ahsare --help`** is about 1 KB, and says that a Python program needs no guide. The whole
  list is `ahsare help all`.

## Not the same as in Python

- `print(d)` of a `defaultdict` shows a plain dict.
- `defaultdict(lambda: len(ids))` that leaves its name has no default: an error of the line.
