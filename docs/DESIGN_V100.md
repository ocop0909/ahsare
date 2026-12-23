# V100: `ahsare look`, one call in place of the first two or three

An agent that is given a job on files looks at them first: `ls`, `head`, then a script of its own that counts which keys there are, which kinds are mixed in a column and which rows are odd. That script is written anew for every job, its answer is read, and both stay in the conversation for every step that follows.

`ahsare look TASK.md sales/ app.log` gives that answer at once:

```text
sales/2025-01.csv .. 2025-12.csv: 12 files with one header, a table of 960 rows, delimiter ","
  region: 4 values: east 254, west 245, north 233, south 228
  qty: int x889 1..9; empty x48 (2025-01.csv:28, ..); text x23 "n/a" (2025-01.csv:30, ..)
  the header again x4: 2025-03.csv:43, 2025-06.csv:43, 2025-09.csv:43, 2025-12.csv:43
```

- **Every row is read**, so what it says holds for the whole file and not for its first lines. When a file is over 256 MB it says how much was read.
- **What most rows share is said once; what few rows do is said with its places.**
- A table (`,` `;` tab `|`), several tables with one header, JSON, JSON lines, a log (each word of the lines that have one form, and the lines of another form), a folder (names, sizes, files of one content). A file up to 2,000 bytes is printed whole.
- A file made to hold a secret (`.env`, `*.pem`, ..) is named and not shown. Nothing is written anywhere.

## What it brings

The six agent jobs of V97, four times each, Claude Sonnet, a prototype of this command with the same output, 2026-12-23. "Look" is one sentence in the prompt that says the command exists.

| | python3 alone | look, then python3 | look, then ahsare |
|---|---|---|---|
| right | 24 of 24 | 24 of 24 | 24 of 24 |
| tokens read | 110,657 | 71,455 (-35%) | 75,710 (-32%) |
| tokens written | 2,072 | 1,426 (-31%) | 1,488 (-28%) |
| turns | 4.4 | 3.1 | 3.2 |
| dollars, as billed | 0.0805 | 0.0800 | 0.0815 |
| dollars, prompt cache in one state | 0.1022 | 0.0800 (-22%) | 0.0815 (-20%) |

The python3 prompt had been sent many times that day and its first request came from the cache; the last line prices the first request of all three alike. The command was made with the data of these six jobs in view, so the numbers have to be shown again on jobs it has not seen before they are used outside this file.

## Tests

`crates/ahsare-cli/tests/look_cli.rs`.
