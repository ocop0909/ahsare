# DESIGN V189: machine code reads and sets fields of objects, makes them and returns them

## What was slow

Machine code (`vmjit_cg.rs`) took only fields that hold numbers of a record held in a place
of the body. Everything else an object-heavy method does was handed back to the
instruction list one instruction at a time (`ahs_step`), each hand-over starting a run of
`vm_run_from`:

- reading a field that holds an object (`self.p`), and any field of a temporary
  (`self.p.x`);
- giving a field an object (`self.p = Vec2(...)`);
- making the record of a new object (`Op::Rec` in `__py_new_Vec2`);
- a global name the loop itself sets (`for b in bs: b.step()` in the script) read before
  the first compile had seen a value in it;
- returning a value that is no number or Bool: the function was handed back to the list at
  its `Ret`, which ran a whole new instruction-list run just to return.

On `bench/pyspeed/made_objects.py` the program was slower with machine code (98 ms) than
without it (87 ms); Python takes 61 ms.

## What changed

1. A new fast case, `FK_FIELD` (`vm::vm_fast`), takes `Field` of a place or temporary
   holding an object, `FieldSet` without an operator into an object in a place, and `Rec`,
   each as the instruction list does it, and answers `FAST_SLOW` for anything else (which
   then goes to `ahs_step` as before). Machine code calls it where it used to hand over;
   `sure_step` no longer counts these as sure hand-overs.
2. `fast` reads a script name with no value at compile time through the fast case when the
   list itself sets the name (`SetG`/`LetG`).
3. `ret_whole`: a return of a value that is no number or Bool, from a place or temporary,
   in a call from machine code, moves the value into `Ctx::flow` (`ahs_ret_whole`) and
   returns `K_LEFT`, which `ahs_call_exit` already takes as the answer. A function entered
   from the list, and one that lends its parameter back, return as before.

## Numbers

Fastest of 11 runs, wall ms, `AHSARE_NATIVE=0 AHSARE_PYTHON=0`; instructions by callgrind
with `AHSARE_JIT_BG=0`:

| program | before | after | without machine code | Python |
|---|---|---|---|---|
| made_objects.py | 98 (1,124M) | 71.6 (847M) | 87 | 61 |
| vec_ops.py | 46 (540M) | 41.4 (496M) | 42 | 39 |

## Checked

- 300 random programs of functions that return lists, texts, maps, tuples, objects and
  `None`, and methods that set fields to objects, numbers and lists
  (`/tmp` generator, kept in the round's notes): output the same as Python and as main, in
  the interpreter, with machine code from the first pass and with the default thresholds.
- 300 realistic and 200 hard random programs of `stability/real_gen.py` and `hard_gen.py`:
  machine code from the first pass, on the second core and by default gives what the
  interpreter gives (the only differences from Python are its 4300-digit limit on printing
  big integers, as before).
- The full bench survey, 422 programs with `bench/parallel`: same output. Moved beyond
  noise: `made_objects.py` 98.5 → 73.5 ms, `parallel/objects.py` 99.9 → 68.0,
  `own_rows.py` 43.3 → 32.9, `dates.py` 380 → 330, `queue_topo.py` 56 → 51,
  `parallel/divide.py` 141 → 100 (2,324M → 2,192M instructions). Two that looked slower
  (`enumerate_loop.py`, `neighbours.py`) run the same instruction count.
- `cargo test -p ahsare-lang`: all pass (new v189_tests.rs).

## Left

An operator on objects inside machine code (`self.p + self.v * dt`) is still handed over:
its method is found at run time, and machine code calls only functions it knows when it is
made.
