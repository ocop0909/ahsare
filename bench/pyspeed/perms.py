# The 40,320 orders of eight numbers from itertools.permutations, counted by a test on each.
import itertools

n = 0
for p in itertools.permutations(range(8)):
    if p[0] < p[-1]:
        n += 1
print(n)
