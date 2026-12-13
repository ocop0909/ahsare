# Drop bursts of repeated events

`events.json` (in the current directory) holds a JSON list of events. Each event has `id` (a string or an integer; `7` and `"7"` are different ids) and `ts`, a time in **seconds** written with at most three decimals (`12`, `12.5`, `12.125`) and never negative.

Print the events that are kept as `<id> <time in whole milliseconds>`, one per line, in input order (`"7"` and `7` both print as `7`).

- An event is kept when no earlier event with the same id was seen, or the last event **seen** with that id (kept or not) is **more than 2 seconds** earlier. So a burst of repeats keeps being dropped while the gaps stay at most 2 seconds.
- A late event (earlier than the latest time of any event before it in the file) is ignored: not printed, and it changes nothing.
- An event without `ts` stops the program with a non-zero exit status and an error message containing the word `missing`.

For the `events.json` given here the output is:

```
a 0
7 500
a 6000
```
