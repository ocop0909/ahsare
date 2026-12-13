# Raise alarms with a cooldown

`config.json` (in the current directory) is an object with two integers, `threshold` and `cooldown_ms`. `readings.txt` has one reading per line, `<time_ms> <value>`, two integers separated by one or more spaces or tabs, sorted by time (equal times are allowed). Blank lines are ignored.

A reading raises an alarm when its value is at least `threshold` and it comes at least `cooldown_ms` after the previous alarm (the first such reading always raises one). Print each alarm as `ALARM <time_ms> <value>`, then a last line `alarms=<number of alarms>`.

For the files given here the output is:

```
ALARM 0 55
ALARM 1000 60
alarms=2
```
