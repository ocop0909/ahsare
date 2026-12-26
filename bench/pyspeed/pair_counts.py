# Counts under (a, b) keys read with get and written back, then a map filled under
# (column, row) keys: the two ways programs keep numbers by a pair.
counts = {}
for i in range(300000):
    a = (i * 7) % 50
    b = (i * 13) % 40
    counts[(a, b)] = counts.get((a, b), 0) + 1
where = {}
for i in range(200000):
    where[(i % 300, i // 300)] = i
print(len(counts), max(counts.values()), len(where), where[(5, 600)])
