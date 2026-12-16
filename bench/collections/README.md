# Collection speed

Small programs that read and write big lists and maps. They exist because every one of them took seconds to minutes before lists and maps were shared inside the interpreter (see "Shared collections" in [docs/DESIGN_V4.md](../../docs/DESIGN_V4.md)).

Run one with `ahsare run --no-return-value bench/collections/map20k.ahs` (a release build).

Wall time of one run on the same Linux x86-64 machine, release builds, main at `52d02f5` against this change:

| Program | What it does | Before | After |
| :--- | :--- | ---: | ---: |
| `map20k` | counts 20000 keys in a map with `m[k] else 0` | 76.2 s | 0.06 s |
| `mapread20k` | fills a map with 20000 keys, then reads each | 37.9 s | 0.04 s |
| `listsum80k` | sums a list of 80000 numbers by index | 49.0 s | 0.05 s |
| `contains20k` | 20000 `m.contains(k)` tests while the map grows | 5.6 s | 0.03 s |
| `fnarg` | passes a list of 20000 items to a function 20000 times | 18.1 s | 0.03 s |
| `nested` | reads fields of 5000 maps held in a list | 24.3 s | 0.03 s |
| `grid` | writes and reads a 300 x 300 list of lists | 153.2 s | 0.08 s |
| `lconcat` | grows a list 20000 times with `xs = xs + [i]` | 2.6 s | 0.01 s |
| `sappend` | grows a string 100000 times with `s += "ab"` | 0.9 s | 0.02 s |
| `model` | pushes to and reads a list field of a model | 2.4 s | 0.03 s |
| `fnmut` | `xs = add(xs, i)` where `add` pushes and returns | 5.6 s | 1.8 s |

`fnmut` is the case that is not fixed: the function and its caller both hold the list while the function changes it, so the list is copied once per call.
