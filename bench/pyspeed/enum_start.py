# Numbered lines as reports write them: `for n, row in enumerate(rows, 1)` at the top of a
# script, 300,000 rows, each line number weighed into a total and kept in a map.
rows = [(i * 7919) % 1000 for i in range(300000)]
total = 0
best = {}
for n, row in enumerate(rows, 1):
    total += n % 7 * row
    if row > 990:
        best[row] = n
print(total, len(best), best.get(999))
