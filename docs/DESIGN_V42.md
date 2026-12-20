# Ahsare 0.4, forty-second round: a long text is shared, not copied

> **Türkçe özet:** Uzun bir metin artık değerin her kopyasında paylaşılıyor: bir isimden okumak, fonksiyona vermek ya da bir listeye koymak metni kopyalamıyor; metin ancak başka bir değer de onu tutarken değiştirilirse kopyalanıyor. Türkçe harfli (ASCII olmayan) uzun metinde her 64. harfin yeri ilk sorulduğunda bir kez çıkarılıyor, böylece `s[i]` ve `s[a..b]` baştan yürümüyor. Türkçe bir metni kelimelere bölen deneme programı 27,7 sn yerine 0,038 sn sürüyor (Python 0,038 sn); `ahsare build` ile derlenmiş hâli 73,8 sn yerine 0,015 sn; öbür metin ve döngü programlarında işlemci işi en çok %1,4 artıyor, `strings` %9 azalıyor.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

A program that cuts a long text into pieces by position (`text[i]`, `text[i..j]`) ran in time that grew with the square of the text's length, a hundred to seven hundred times slower than Python on texts of a few hundred thousand characters. Two causes, both in the interpreter:

- Every read of a name that holds a text copied the text. The value of a heap text was a `String`, so `Value::clone` copied every byte; `s[i..i + 3]` of a 400,000-byte text spent 94% of its time in `memcpy`. A text passed to a function was copied the same way.
- For a text that is not all ASCII, `s[i]` and `s[i..j]` walked from the first character to the `i`-th, every time. An ASCII text already knew its positions (round twenty-seven); a Turkish one did not.

## What changed (`text.rs`)

- A text longer than `INLINE` (30) bytes lives behind an `Arc`: copying the value adds an owner. A change through `&mut` (`push_str`, `+=`, `make_string`, `ascii_case`, `clear`) copies the characters first only when another value still owns them, so a text built with `+=` in a loop is still changed in place. No `Weak` is ever made, so a count of one means sole ownership; the check is a plain load instead of the compare-and-swap `Arc::get_mut` does, which cost more than the append it guarded.
- The count of characters moved into the shared part with the text. Beside it, for a heap text of at least 256 bytes that is not all ASCII, the byte position of every 64th character is worked out the first time a position is asked for, and a position is then a walk of at most 63 characters from the nearest mark. A change forgets the count and the marks.
- `Text::with_capacity(n)` keeps a text inside the value for `n` up to 60 bytes: interpolated texts such as `"{i},{i * 2}"` are given a room estimate above 30 and ended up on the heap though they fit inline. Moving to the heap happens when a text grows past 30 bytes.

## The same in built programs (`aot_runtime.c`)

`ahsare build` had the same fault in a worse form: its runtime counted the characters of a text again on every `len(s)`, `s[i]` and `s[i..j]`, ASCII or not, so a loop over a long text was quadratic in every case. A built text never changes once made, so `AStr` now keeps its character count (counted once) and, for a text of 256 bytes or more that is not all ASCII, the byte position of every 64th character (made the first time a position is asked for, freed with the text). An ASCII text answers a position at once.

Nothing in the language changes.

## Measured

Interpreter (`AHSARE_NATIVE=0`), release builds on the cloud machine, Python 3.13.18:

| Program | before | after | Python |
| :--- | ---: | ---: | ---: |
| `bench/textmap/slices` (new; Turkish text cut into 32,000 words, 2,000 words read through a function) | 27.7 s | 0.038 s | 0.038 s |
| 57,000 three-character slices of a 400,000-character ASCII text | 0.47 s | 0.011 s | 0.022 s |
| 28,500 of a 200,000-character text of `é` | 2.1 s | 0.008 s | 0.016 s |

Built with `ahsare build` (clang 18):

| Program | before | after |
| :--- | ---: | ---: |
| `bench/textmap/slices` | 73.8 s | 0.015 s |
| the ASCII slices above | 26.5 s | 0.004 s |
| the `é` slices above | 11.7 s | 0.005 s |

Instruction counts (callgrind), before and after: `records` 233.5M and 233.5M, `sieve` 380.1M and 380.1M, `concat` 357.9M and 362.8M (+1.4%), `tokens` 791.3M and 789.0M, `mapbuild` 2,057M and 2,045M, `groups` 533M and 512M, `strings` 713M and 649M (-9%, the inline interpolation), `wordcount` 447M and 455M (+1.9%). Wall times of the eleven loop programs and the textmap programs are within the run-to-run spread except `strings`, which is unchanged after the inline fix (a first version without it was 38% slower).

## Tests

- `text.rs`: a copy shares a long text until one side changes (`push_str`, `ascii_case`, `clear`, `into_string`, `make_string`); positions, characters and slices of a 1,100-character text of mixed one- to four-byte characters agree with a walk from the start at and around the marks, and a change forgets them.
- Built against interpreted: `scripts/native_equivalence.py` 54 programs matched (the 2 others use what `build` refuses, as before); 80 random programs that index and slice texts of 0 to 3,000 characters mixing one- to four-byte characters and combining marks (positions inside, at, past the end and negative; 160 lines of output each) printed the same built and interpreted. The `aot` lang tests (30) and `run_native_cli` passed.
- Lang tests 515 passed; the CLI test files run one at a time (jit, run_native, py_outside, tape, read_ahead, prove, showcase, verify, rule, check_since, guide, doc_versions, mcp_check, tools) passed; the browser build passed its 153 checks.
