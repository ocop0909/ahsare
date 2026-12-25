# DESIGN V144: `True` and `2.0` as keys, and texts unpacked, as Python does

In Python `True == 1` and `2.0 == 2`, so `d[True]` and `d[1]` are one key, and the key keeps
the form it was first written in: `{x > 0: ...}` prints `{True: ..., False: ...}`, and
`{2.0: "a"}` stays `{2.0: 'a'}` after `d[2] = "b"`. Ahsare kept such keys as the whole
number they equal, so they printed as `1`, `0` and `2`. In 963 random programs that Python
runs to the end, 422 printed differently from Python, most of them for this reason.

## What changed

While a program runs by Python's rules, a `True`, `False` or whole `Float` key at the top
level is kept as the number's key with one letter after it (`t` for a Bool, `g` for a
Float). The number's hash is its hash, and it is the same key as the number
(`dict::key_eq`, `dict::int_form`), so finding, adding and removing work across the forms,
and a set of whole numbers that holds one keeps CPython's order (DESIGN_V139). The key turns
back into the value it was written as (`map_keys::decode`). Inside a tuple key the number
still stands for it, so `(True, 1)` and `(1, 1)` stay one key. Ahsare's own programs, which
do not run by Python's rules, keep such keys as before. A map literal with such a key is
made at run time, not once ahead.

## Texts unpacked into names

Python unpacks any iterable of the right length, a text too: `for k, v in ["ab", "cd"]`
gives `k = "a"`, `v = "b"`, and `x, y = "hi"` works. Ahsare stopped with "Cannot unpack a
String value into 2 names", the largest group of what was left (98 of the 963 programs).
Now, while a program runs by Python's rules, a text of as many characters as names gives one
character to each, and one of another length raises Python's `ValueError` (not enough /
too many values to unpack). Built programs do the same (`ahs_f_unpack`).

## Measured

- 963 random programs: different from Python 422 → 27 (153 with the keys alone), none
  newly different, the same with machine code from the first pass. 795 programs with
  number keys: 257 → 60.
- Set and map fuzzers: no newly different program. Survey of the 392 bench programs:
  same output, total 6,618 → 6,581 ms. `scripts/native_equivalence.py`: no mismatch.

## Left

A built program still prints such keys as the number, and a whole `Float` inside a tuple
key prints as an `Int`.
