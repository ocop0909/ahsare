grid = [[1, 2], [3, 4]]
for row in grid:
    row.append(sum(row))
print(grid)
stats = [{"n": 0}, {"n": 5}]
for s in stats:
    s["n"] += 1
print(stats)
