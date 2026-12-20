def cell(i, j):
    s = 0
    for k in range(60):
        s = (s * 31 + i * 7 + j * 13 + k) % 1000003
    return s
grid = [[cell(i, j) for j in range(300)] for i in range(300)]
print(sum(sum(r) for r in grid), grid[17][42])
