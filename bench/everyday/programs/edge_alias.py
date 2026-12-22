def step(state):
    state = dict(state)
    state["n"] += 1
    return state
s = {"n": 0}
first = s
for _ in range(3):
    s = step(s)
print(s, first)
def best(xs, key):
    top = xs[0]
    for x in xs[1:]:
        cand = x
        if key(cand) > key(top):
            top = cand
    return top
print(best([3, 9, 2], lambda v: v))
grid = [[0] * 3 for _ in range(2)]
row = grid[0]
row[1] = 5
row = [7]
print(grid, row)
a = b = []
a.append(1)
a = a + [2]
print(a, b)
def trim(xs):
    out = xs
    while len(out) > 2:
        out = out[1:]
    return out
q = [1, 2, 3, 4]
print(trim(q), q)
