# Cells of a grid written and updated in place: 40 passes over a 200 x 200 grid of Ints
# and one of Floats.
n = 200
grid = [[0 for k in range(n)] for i in range(n)]
heat = [[0.0 for k in range(n)] for i in range(n)]
for r in range(40):
    for i in range(n):
        for k in range(n):
            grid[i][k] = (i * k + r) % 7
            heat[i][k] += grid[i][k] * 0.5
total = 0
warm = 0.0
for i in range(n):
    for k in range(n):
        total += grid[i][k]
        warm += heat[i][k]
print(total, warm)
