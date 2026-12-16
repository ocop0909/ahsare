# Shortest way through a maze

`maze.txt` (in the current directory) is a rectangular grid, one row per line. `#` is a wall, `.` is free, `S` is the start and `E` is the exit (each appears exactly once). A step moves one cell up, down, left or right onto a cell that is not a wall. The grid can be up to 150 rows by 150 columns.

Print two lines:

1. `steps=<n>`, the smallest number of steps from `S` to `E`, or `steps=none` when the exit cannot be reached;
2. `reachable=<count>`, the number of cells that can be reached from `S`, counting `S` itself (and `E` when it can be reached).

For the file given here the output is:

```
steps=7
reachable=13
```
