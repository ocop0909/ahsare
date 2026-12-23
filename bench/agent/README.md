# Six jobs, given to an agent twice

> **Türkçe özet:** Aynı altı iş bir modele iki kez verildi: bir kez Python ile, bir kez Ahsare ile. İkisi de altısını doğru yaptı. Ahsare daha pahalıya geldi: üçte bir daha fazla yazılan belirteç, 39'a karşı 29 tur. Fark, modelin yazdığı Python'un Ahsare'de henüz çalışmayan yerlerinden geldi.

2026-12-23, Claude Sonnet through Claude Code, one run of each job on each side, the build before this file (`exp/bin`, taken from `55bbd68`). `setup.py` makes the folders and the texts of the jobs, `check.py` grades what was left in them. The Python side was told to use `python3`, the Ahsare side to read the skill page and use `ahsare`.

| | Python | Ahsare |
| --- | ---: | ---: |
| jobs done right | 6 of 6 | 6 of 6 |
| turns of the model | 29 | 39 |
| tokens written by the model | 9,555 | 12,670 |
| answers with an error | 0 | 7 |

| job | turns, Python / Ahsare | tokens written, Python / Ahsare |
| --- | --- | --- |
| t1 a report from broken CSV files | 4 / 4 | 1,143 / 1,048 |
| t2 fetch twice at a price, join, publish | 6 / 13 | 1,958 / 4,652 |
| t3 find why a total is wrong | 4 / 5 | 1,096 / 1,588 |
| t4 tidy a folder that has no copy | 6 / 6 | 2,942 / 2,415 |
| t5 order packages by their dependencies | 4 / 6 | 1,160 / 1,638 |
| t6 figures from a log | 5 / 5 | 1,256 / 1,329 |

One run each is an indication, not a measurement: two runs of one side differ too.

What cost the turns, all of it Python the model wrote without a second thought:

- `ahsare resume` refused a run that had ended well. The model looked at the data first and then wanted to go on with a longer script, which is what `resume` should be for.
- `import collections` with `collections.Counter(..)`, `from decimal import Decimal`, `line.split(":", 1)` and `returns[a, b]` were errors. The last is mended.

## The second time: three runs of each job

The same day with the released 0.4.0-alpha.11, Claude Sonnet 5.6, 36 sessions:

| | Python | Ahsare |
| --- | ---: | ---: |
| jobs done right | 18 of 18 | 15 of 18 |
| turns of the model, mean | 4.6 | 6.9 |
| tokens written, mean | 2,124 | 3,531 |
| tokens read, mean | 113,081 | 227,542 |
| cost a job, mean | $0.102 | $0.182 |

All three wrong ones are t2, for one reason: the model wrote `ahsare check job.py && ahsare job.py`, and `check` ran the program, so the calls that cost money were made twice. `check` runs nothing since 0.4.0-alpha.12. Reading the skill page and the guide is part of what Ahsare costs here; the rest is turns spent on Python that is still an error (`decimal`, a call in the middle of `a <= f(x) <= b`, `for _, _, files in os.walk(..)`).

## From the first time

The model did not call `ahsare why` in t3: it found the fault by reading. In t4 it used `plan` and `apply` as the page advises, at no extra cost.
