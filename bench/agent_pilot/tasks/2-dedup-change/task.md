# Change a deduplication rule

`main` (in this directory) reads `events.json`, a JSON list of events with `event_id` (a string) and `event_time_ms` (an integer, milliseconds), and prints the events it keeps as `<event_id> <event_time_ms>`, one per line, in input order. Today it drops an event that comes less than 100 ms after the previous event of any id, and stops with an error at an event whose time is earlier than the one before it.

Change the rule; keep the output format and the error for an event without `event_time_ms` (non-zero exit status, a message containing `missing`):

1. Events are compared only with events of the **same** `event_id`.
2. The time is measured from the last **kept** event of that id.
3. The window is **250 ms**, and an event exactly 250 ms later is **dropped**: it must come more than 250 ms later to be kept.
4. A late event (its time is earlier than the latest time seen so far in the file) is now **ignored**: it is not printed and changes nothing. The program no longer stops there.

For the `events.json` given here the output after the change is:

```
a 0
b 100
a 300
```
