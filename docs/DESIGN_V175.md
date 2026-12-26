# DESIGN V175: `[x] + rest` grows the list just made; list slices are cut in place

A recursive function that builds lists, as a model writes it by hand, joins and cuts lists
on every call:

    def perms(xs):
        ...
        for i in range(len(xs)):
            for p in perms(xs[:i] + xs[i + 1:]):
                out.append([xs[i]] + p)

`bench/pyspeed/perms_built.py` (new: the 40,320 orders of eight numbers built this way) took
84 ms in `ahsare run`, Python 57 ms.

## What changed

- `a + b` of two lists that join (a list with a list, a tuple with a tuple, bytes with
  bytes, within the length limit) is answered at the top of `vm_bin`: the right list is read
  where it is, and the left one, taken out of its temporary, grows in place when nothing
  else holds it (`List::join`). That is the case of `[xs[i]] + p` and `xs[:i] + xs[i + 1:]`,
  whose left side is a list just made. A list a name or another list still holds is copied
  as before, now at its full length at once (`Items::joined`, also used by the general `+`),
  with no second allocation to grow it.
- `xs[a:b]` of a list with whole-number or missing bounds is cut in `meth_call`, with the
  bounds read where they are, instead of going through the general method table with the
  bounds copied.
- Under Python's rules a `Bool` bound counts as 0 or 1, as Python counts it: `xs[True:3]`
  was an error.

## Measured

`perms_built.py`, fastest of several runs on this host: 84 ms before, 65 ms after; Python
57 ms. Instructions (callgrind, `AHSARE_JIT_BG=0`): 993 million before, 741 million after.

The bench survey (409 programs incl. `bench/parallel`) prints the same output before and
after; only `perms_built.py` moved.

## Checked

- 400 random scripts of joins and slices (lists, tuples, bytes, mixed kinds, negative,
  missing, out-of-range and `True` bounds, `+=`, a list joined to itself, a list a function
  hands back), interpreter and `AHSARE_JIT_AT=1`, against the old build and Python: no run
  changed for the worse; 107 changed, all of them toward Python's output (a `True` bound).
- 400 random general programs: same output as before, machine code as the interpreter.
- `cargo test -p ahsare-lang`, with a test that a list a name holds is left as it was after
  it is joined.
