# Drop repeated events

`events.json` (in the current directory) holds a JSON list of events. Each event is an object with `event_id` (a string) and `event_time_ms` (an integer, milliseconds); other fields may appear and are ignored.

Print the events that are kept, one per line, as `<event_id> <event_time_ms>`, in input order.

- An event is dropped when it comes less than 100 ms after the last **kept** event with the same `event_id`. An event exactly 100 ms later is kept.
- Events with different ids never affect each other.
- The input must be sorted by `event_time_ms` (equal times are allowed). If an event's time is earlier than the time of the event before it, the program must stop with a non-zero exit status and an error message containing the word `late`.
- If an event has no `event_time_ms`, the program must stop with a non-zero exit status and an error message containing the word `missing`.

Lines printed before such an error do not matter. For the `events.json` given here the output is:

```
door 0
door 160
```
