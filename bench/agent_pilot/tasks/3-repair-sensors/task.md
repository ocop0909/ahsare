# Repair a sensor report

`main` (in this directory) is meant to read `readings.csv` and print one line per sensor, in alphabetical order of the sensor name:

```
<sensor> count=<number of readings> min=<smallest value> max=<largest value> total=<sum of values>
```

`readings.csv` starts with the header line `sensor,value`; every other non-blank line is `<sensor>,<value>` with an integer value (it may be negative). Blank lines are ignored. The file may use Windows line endings (`\r\n`). A file with only the header prints nothing.

The program has bugs. Fix them so it prints the right report for every such file. For the `readings.csv` given here the output is:

```
humidity count=2 min=40 max=45 total=85
temp count=3 min=-3 max=7 total=6
```
