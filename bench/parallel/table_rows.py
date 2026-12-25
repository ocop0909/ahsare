# A table built a row at a time, each cell scored on its own: many small jobs, one per row.
def cell(i, j):
    h = 0
    for k in range(2000):
        h = (h * 31 + i * j + k) % 1000003
    return h

table = []
for i in range(300):
    row = []
    for j in range(60):
        row.append(cell(i, j))
    table.append(row)
print(len(table), sum(sum(r) for r in table))
