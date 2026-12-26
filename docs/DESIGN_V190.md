# DESIGN V190: an operator on objects inside machine code calls the method itself

## What was slow

Machine code (`vmjit_cg.rs`) took `Op::OCall` (`a + b`, `a * k`, DESIGN_V174) only for two
numbers. With an object on the left it handed the instruction to the instruction list
(`ahs_step`): a new run of `vm_run_from` for the one instruction, which then pushed the
method's frame and entered its machine code. In `Body.step` of
`bench/pyspeed/vec_ops.py` (`self.p = self.p + self.v * dt`) that happened twice a call.

## What changed

`OCall` whose operands are not two numbers now calls `vmjit::ahs_ocall`, which does what
`call_op!` in `vm.rs` does without starting an instruction-list run:

- it picks the function as DESIGN_V188 does (`AhsareInterpreter::ocall_target`: the
  class's own `__py_c_<class>___<op>__`, else the operator's function);
- it checks what `call_op!` checks (no trace, call depth, nesting, room for the frame) and
  otherwise hands the instruction over as before, so errors keep their words;
- when the function has machine code for calls (`call0`), it calls it as machine code calls
  a function (`vmjit_cg::call_with`): same context, `ENTRY_CALLED`, depth plus one; a plain
  return comes back in `Ctx::ret_tag`/`ret_val`, an object through `Ctx::flow`
  (DESIGN_V189), anything else goes on in the function's instruction list from where its
  machine code stopped, as `ahs_call_exit` does;
- an error is handled as `ahs_call_exit` handles one: a `try` of the calling body, or the
  error noted for the caller's line.

No borrow of the interpreter or of the frame is held across the call to machine code, which
uses both through the context.

After the call machine code treats the frame as after any call: the answer's place is
unknown, the arguments' places are empty and every script name may have changed.

The operator now also counts one call where Python counts one: before DESIGN_V188 each
operator on objects went through `__py_o_<op>` as well, so recursion through an operator
reached the call limit at half Python's depth.

## Numbers

`bench/pyspeed/vec_ops.py`, fastest of 11 runs, wall ms: 41.8 → 37.3 (496M → 409M instructions by callgrind with `AHSARE_JIT_BG=0`).
Python 3: 39.9 ms, so the program is now quicker than Python. Since DESIGN_V188 it went
76 → 37.3 ms.

## Checked

- 300 random programs of operators on objects in hot loops whose methods return objects,
  numbers, lists and texts, change a script name, raise, divide by zero or recurse through
  the operator, under `try`: output the same as Python in the interpreter, with machine
  code from the first pass and with the default thresholds. The 600 random class programs
  of DESIGN_V188: output and errors the same as main in all three.
- 300 realistic and 200 hard programs of the stability generators: machine code in three
  modes gives what the interpreter gives.
- The full bench survey, 422 programs with `bench/parallel`: same output; only
  `vec_ops.py` moved beyond noise (`parallel/divide.py` moves by up to 2% in instructions
  between two runs of one build, from its threads; on one thread both builds count the
  same).
- `cargo test -p ahsare-lang`: all pass (new v190_tests.rs).
