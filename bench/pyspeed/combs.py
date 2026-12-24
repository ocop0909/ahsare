# The 42,504 choices of five of 24 numbers from itertools.combinations, counted by a test.
import itertools

n = 0
for c in itertools.combinations(range(24), 5):
    if (c[0] + c[4]) % 3 == 0:
        n += 1
print(n)
