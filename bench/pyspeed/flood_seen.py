# A recursive flood fill of a 30 by 30 grid, run 30 times, that keeps the cells it has
# reached in a set handed down the calls: `(r, c) in seen` and `seen.add((r, c))`.
def flood(grid, r, c, seen):
    if r < 0 or c < 0 or r >= len(grid) or c >= len(grid[0]) or (r, c) in seen or grid[r][c] == "#":
        return 0
    seen.add((r, c))
    return 1 + flood(grid, r + 1, c, seen) + flood(grid, r - 1, c, seen) + flood(grid, r, c + 1, seen) + flood(grid, r, c - 1, seen)


grid = ["".join("#" if (x * 3 + y * 5) % 7 == 0 else "." for x in range(30)) for y in range(30)]
total = 0
for _ in range(30):
    total += flood(grid, 1, 1, set())
print(total)
