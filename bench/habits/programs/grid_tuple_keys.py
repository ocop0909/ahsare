grid = {}
for r in range(3):
    for c in range(3):
        grid[(r, c)] = r * 3 + c
total = sum(grid[(r, r)] for r in range(3))
print(total, (1, 2) in grid, (5, 5) in grid, grid.get((9, 9), -1))
