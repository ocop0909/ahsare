# V99: a resumed run never pays twice

First released in 0.4.0-alpha.13.

In the third six-job experiment one of 54 runs was wrong. An agent fetched two files with a command that costs money, stopped to look at them, and wrote the rest of the program. The longer program began with `if not os.path.exists("users.json")`. The run before had not asked that, so `ahsare resume` held it for another program, took everything back and ran both commands a second time. Not running them again is the only thing `resume` is for.

## What changed

- **A look may come in between.** When the mended program looks at something the run before did not look at, the answer is what it would have seen at that moment. The journal says whether a file was there before a step (`disk::since`); a file that no step and nobody else touched is as it is now. The run before is then given back from the same place on (`tape.rs`, `looked_then`).
- **It stops rather than starting over.** When the program differs before its first command, and that command was finished in the run before, `resume` ends with status 1, changes nothing, and names the command. Before, it said "it ran from the start" after it had done so.

A program that differs after a command it was given back goes its own way from there, as before, and says which commands were run in the run before.

## Smaller things the same experiment showed

- `C = collections.Counter` is `Counter`.
- `stat.filemode`, `sys.version_info`, `sys.version`, `sys.byteorder`.
- `except SystemExit` takes `sys.exit(..)`, with `e.code`; `open(.., "x")`; `min([])` is a `ValueError`.

## Tests

`crates/ahsare-cli/tests/resume_cli.rs` (the program of the experiment, made smaller, and a stopped one), `bench/everyday/resume_fuzz.py` (a stopped run must have left the folder as it was), `v97_tests.rs`.
