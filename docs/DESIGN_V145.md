# DESIGN V145: tuple keys with `True` or `2.0` in them, and `-0.0`

DESIGN_V144 keeps a `True`, `False` or whole `Float` key in the form Python wrote it, as the
same key as the whole number. Inside a tuple key it still wrote the number, so
`{(2.0, 1): ...}` printed `(2, 1)` and `(True, 1)` printed `(1, 1)`: all 27 of the 963
random programs that still printed differently from Python came from this. And `-0.0`, a
key Python keeps with its sign, printed as `0.0`.

## What changed

- Inside a tuple key a `True`, `False` or whole `Float` is written in its own form too.
- `map_keys::canonical` gives a tuple key with every such item written as the number. The
  hash of a tuple key is the hash of that text (`dict::hash_of`), and two tuple keys are one
  key when those texts are the same (`dict::key_eq`), so `(True, 1)`, `(1.0, 1)` and
  `(1, 1)` are one key, kept as it was first written.
- `-0.0` is kept with a letter of its own (`m`) and turns back into `-0.0`.

## Measured

- 963 random programs that Python runs to the end: all print what Python prints (27
  differed before). 795 programs with number keys: all the same as Python (60 before).
  None newly different; the same with machine code from the first pass.
- Set and map fuzzers: no newly different program. Survey of the 393 bench programs: same
  output. `scripts/native_equivalence.py`: no mismatch.
