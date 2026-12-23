# V100: `ahsare look`, one call in place of the first two or three

First released in 0.4.0-alpha.13.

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

Six agent jobs that were written before the command was tried on them (`bench/look/jobs.py`: a staff table, a proxy log of two formats, events, 40 settings files, a bug in a small module, a printed report), four times each, Claude Sonnet through `claude -p`, 2026-12-23. Every run has a new folder, so no prompt is in the cache before it; dollars as billed. A program checks each answer.

| | python3 | look, then python3 | look, then ahsare |
|---|---|---|---|
| right | 24 of 24 | 24 of 24 | 24 of 24 |
| tokens read | 114,794 | 76,443 (-33%) | 75,625 (-34%) |
| tokens written | 1,736 | 1,274 (-27%) | 1,296 (-25%) |
| turns | 4.8 | 3.2 | 3.2 |
| dollars | 0.0939 | 0.0782 (-17%) | 0.0772 (-18%; 90% of resamples: -21% .. -15%) |

The prompt of the second and third column says in one sentence that `ahsare look` exists, what it prints, and that the data need not be looked at twice. Is it that sentence which saves? The same advice without the command, "begin with one call that shows ... of every file", given to python3:

| | python3 | the advice, python3 |
|---|---|---|
| right | 24 of 24 | 24 of 24 |
| tokens read | 107,949 | 93,563 (-13%) |
| tokens written | 1,628 | 2,356 (+45%) |
| dollars | 0.0905 | 0.1041 (+15%) |

The agent then writes the looking program itself, every time.

What these numbers do not say: they are of short jobs on files, one model and one day. The saving comes from `look` and not from running the script with Ahsare. On the small bug without data (h5) it was 5 to 7%, on 40 settings files between nothing and 12%. Without the sentence in the prompt, or the skill page, an agent does not know the command.

The jobs showed what the first version told badly. Added after the measurement: printed reports by their columns, JSON among the lines of a log, one of many small files, numbers such as `1,008`.

## Tests

`crates/ahsare-cli/tests/look_cli.rs`.
