# A loop over the places of a list, reading the element at each place: Python's
# `for i in range(len(xs))`.
def score(x):
    h = 0
    for k in range(3000):
        h = (h * 31 + x + k) % 1000003
    return h

xs = [i * 7 % 1000 for i in range(3000)]
best = []
for i in range(len(xs)):
    best.append(score(xs[i]))
print(len(best), sum(best), max(best))
