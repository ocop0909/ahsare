# Ahsare 0.4: built programs read their command line and standard input

> **Türkçe özet:** Makine koduna çevrilen programlar artık `sys.argv`, `input()` ve `sys.stdin` okuyabiliyor; önceden bunları kullanan her program yorumlayıcıda kalıyordu. `ahsare run program.py a b < girdi.txt` ikinci çalıştırıştan sonra derlenmiş programı kullanıyor: borudan gelen girdi bir kez okunuyor ve iki motora da aynı baytlar veriliyor. Girdiyi bir insan klavyeden yazıyorsa program yorumlayıcıda kalıyor. 60.000 satırlık bir metinde kelime sayan program: Python 103 ms, yorumlayıcı 136, derlenmiş 86.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

A program a model writes to process data often reads it from standard input or takes a file name on its command line. `ahsare build` refused every program that touched `sys.argv`, `input()` or `sys.stdin`, so these programs never got machine code. And `ahsare run` started a built program with no arguments and no input, so it could not have used one either.

## What

- The native runtime has `__py_argv` and `__py_stdin`. `main` keeps its `argc`/`argv`. `sys.argv[0]` is the file named in AHSARE_ARGV0 when `ahsare run` starts the program, else the binary's own path. Standard input is read in binary mode on Windows, as the interpreter reads it: `input()` takes one line without its end (and a `\r` before it), at the end of input it stops with the interpreter's words; `sys.stdin.read()` takes all that is left; a line read keeps its end. Text that is not UTF-8 stops with the interpreter's message. What the program printed before is written out before it waits for a line.
- `ahsare run` passes the program's own arguments to a built program. When the program's text names `stdin` or `input(` and standard input is a pipe or a file, it reads all of it once and gives the interpreter a copy (`set_program_stdin`) and the built program the same bytes through a pipe, because in automatic mode the two may run side by side. When standard input is a terminal, the interpreter alone runs the program, so lines are read as a person types them. `ahsare run --native` gives the built program this process's standard input as it is.

Still interpreter only: `os`, `subprocess`, `json`, `re` and the other parts of Python's library that reach outside the program (`__py_sys`).

## Measured

A program that counts the words of 60,000 lines on standard input, median of 7, ms: Python 3.13 103; interpreter 136; built binary 86; `ahsare run` once the build is kept 98.

## Checked

- The built program and the interpreter read the same lines, the same rest and the same end of input (`v74_tests.rs`), and give the same answer through `ahsare run`, `--interp`, eager and `--native` with arguments and piped input (`run_native_cli.rs`).
- The CLI tests that read input or run programs (`run_native_cli`, `py_outside_cli`, `read_ahead_cli`, `prove_cli`, `showcase_cli`, `tape_cli`) pass; `py_outside_cli` now shows `sys.argv` built and `os.listdir` still refused. Library tests pass.
