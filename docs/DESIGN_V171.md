# DESIGN V171: `@cache` of two or three whole numbers keeps one number per result

`@lru_cache` over a function of two or three arguments is how a model writes most dynamic
programming in Python:

    @lru_cache(maxsize=None)
    def ways(n, k):
        ...
        return ways(n - k, k) + ways(n, k - 1)

Since DESIGN_V34 such a function first looks for the list `[n, k]` in a map of the script.
So every call made a list, wrote it out as a map key, and looked for that key, and every
result written wrote the key out again. `bench/pyspeed/cache_ways.py` (about 90,000 kept
results) took 41 ms, Python 33 to 41 ms on this host.

## What changed

The key of two arguments is now `__py_key2(n, k)` (three: `__py_key3`), new in `pyrt.rs`, with
`ahs_f___py_key2` / `ahs_f___py_key3` in built programs:

- When every argument is a whole number from 0 up to a bound (2^31 for two, 2^20 for three),
  the key is one number, `n * 2^31 + k` (three: `(a * 2^20 + b) * 2^20 + c`). A map finds a
  whole-number key by its number (DESIGN_V130), with no list and no text made.
- `True`, `False` and a `Float` that is a whole number in that range (`2.0`, `-0.0`) give the
  key of the number they equal, as Python's `lru_cache` finds `f(True, 2.0)` under `f(1, 2)`.
- Any other argument (a negative number, a larger one, a text, a tuple, `None`) gives the
  list of the arguments, as before. A number and a list never share a key, so each result
  still has its own place.

## Measured

- `bench/pyspeed/cache_ways.py`: 39 / 22 ms (main / new; Python 31 in the same run, 33 to 41
  in others on this host, whose times move by up to 40%). Instructions 364M / 225M.
- The `memo` program of this round (the same function and a dictionary-kept Fibonacci):
  42.8 / 27.1 ms, Python 34.7.

## Checked

- 200 generated programs: one to three cached functions of two or three arguments, called
  with whole numbers on both sides of the bounds, negative numbers, `True`/`False`, `2.0`,
  `0.5`, `-0.0`, `1e300`, `2**40`, texts, tuples and `None`. Each function records its calls,
  so a miss that Python does not make shows. Half of them also have the recursive `ways`
  called with `5.0` and `True`. All 200 give Python's output. 31 of them built to machine
  code give the same output as with the build before. 21 programs with values that fit
  in 64 bits, built: Python's output.
- 400 general generated programs: no difference. Survey of the bench programs: same output.
- Library tests, with `v166_tests.rs`; clippy.
