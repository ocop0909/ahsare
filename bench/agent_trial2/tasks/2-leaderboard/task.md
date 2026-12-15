# Print a leaderboard

`scores.json` (in the current directory) is a list of players. Each player is an object with `name` (a string without spaces, unique), `team` (a string without spaces) and `points` (a list of one or more integers, which may be negative).

Print the players, best first: higher total first; with equal totals the higher average first; with both equal, names in ascending order (plain character order, so `Zed` comes before `amy`). One line per player:

```
<rank>. <name> <total> <average>
```

- `<rank>` is the player's position, right-aligned to the width of the largest rank printed. Players with the same total and the same average share a rank, and the next rank skips accordingly (1, 2, 2, 4).
- `<name>` is padded with spaces on the right to the length of the longest name.
- `<total>` is right-aligned to the width of the widest total (a minus sign counts).
- `<average>` is total divided by the number of points, always with exactly two digits after the point. The number of points is always 1, 2, 4, 5 or 10, so two digits are exact.

Then print an empty line and one line per team, `<team>: <sum of its players' totals> (<number of players>)`, the team with the higher sum first and equal sums in ascending order of team name.

For the file given here the output is:

```
1. bo     30 15.00
2. Ada    30 7.50
2. cy     30 7.50
4. Dmitri -4 -4.00

red: 60 (2)
blue: 26 (2)
```

An empty list prints only the empty line.
