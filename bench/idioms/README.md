# Everyday idioms

113 short pieces of Python, most of them several idioms in one line. `python3 bench/idioms/run.py <ahsare>` takes them apart into 487 programs, one for each `print` argument with the lines before it, and runs each by CPython and by Ahsare.

| | the same | an error | something else |
| --- | ---: | ---: | ---: |
| before this round | 308 | | |
| 2026-12-23 (0.4.0-alpha.10) | 419 | 54 | 14 |
| 2026-12-23, bytes and whole numbers without a top | 435 | 46 | 6 |
| 2026-12-23, the differences without a word | 442 | 45 | 0 |
| 2026-12-23, generators that never end | 444 | 43 | 0 |

A list of work, not the share of scripts that run: when one line of a piece fails, every program that holds it fails. It was written after `bench/everyday` stood at 50 of 55, to find what that collection does not show.

None prints something else any more. One known difference is not in the list: a name that holds a `range` is shown as a list.
