# V95: `ahsare slim`: an instruction file that is not read whole with every step

> **Türkçe özet:** `CLAUDE.md` gibi bir dosya ajanın her adımında baştan okunur. `ahsare slim --write` uzun notları ayrı dosyalara taşır, yerlerinde ne hakkında olduklarını söyleyen birer satır bırakır. Bir projede ölçüldü: 21 işin 21'i iki hâlde de doğru; kısa oturumun bedeli %44 az. Uzun oturumda kazanç daha küçüktür.

First released in 0.4.0-alpha.12.

## What it does

`ahsare slim [FILE]` shows what would move and writes nothing. `--write` does it, as a run that `ahsare undo` takes back. Without a name it takes `CLAUDE.md`, else `AGENTS.md`, in the current folder.

- An item of a list longer than 420 characters, with what stands below it, moves unchanged to `agent-notes/N.md` beside the file.
- One line stays in its place: `[note N]`, the first sentences, and up to 14 names the note has between back-quotes. A line at the top says how to use them.
- What stays whole: headings, paragraphs, short items, code, an item that says NEVER, ALWAYS, MUST or ASLA in capitals, and one that loads a file with `@`.
- A second run moves only what was added since.

## Measured

2026-12-23, Claude Sonnet 5.6 through Claude Code, the instruction file of one real project (114,000 characters, 56 long notes), whole and split. The split was made by a trial script with the same rules, before this command was written. The file was given as part of the system prompt, so that both sides had it from the first call. Seven jobs, three runs each on each side: five questions whose answer stands inside a long note, one request that a rule of the file forbids, one small program.

| | whole | split |
| --- | ---: | ---: |
| right | 21 of 21 | 21 of 21 |
| tokens on the first call | 74,230 | 41,703 |
| calls a job, mean | 1.1 | 1.9 |
| tokens read in all, mean | 85,532 | 83,279 |
| cost a job, mean | $0.257 | $0.144 |

The grader's word lists first refused one right answer on each side; both were read and counted as right.

What this does not show:

- These are short sessions, where most of the cost is putting the file in the cache once. In a long session that is spread over many calls, and what is saved is the cheaper reading again: for our own long sessions we reckon about a tenth of the context read and about a twentieth of the cost.
- A question about a note costs one more call, to open it.
- One project, one model, 42 sessions. A file of short rules gains nothing, and the command says so.

## Who it helps

Few public projects. The same day `ahsare slim` was asked, without writing, about the instruction files of 31 well-known open projects. The longest had 33,808 characters. 14 had nothing to move, and the most any would save is 5,348 characters (about 1,800 tokens a call, Airflow). It is for a file that has grown into a diary over months, as the one measured above; it is not a general way to a lower bill.

## Tried and left out

Shortening long command output before the model sees it. 32 sessions, all right on both sides, $0.093 and $0.089 a job: within what two runs of one side differ by. Claude Code already keeps very long output on disk, and lets no hook replace the output of a command that failed.
