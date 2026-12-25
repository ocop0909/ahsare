# A call that reads both the place and the element: Python's `enumerate`, and a loop over
# `range(len(xs))` reading `xs[i]`.
def weigh(i, x):
    h = 0
    for k in range(2000):
        h = (h * 31 + x + i * 7 + k) % 1000003
    return h

xs = [v * 13 % 997 for v in range(2500)]
a = []
for i, x in enumerate(xs):
    a.append(weigh(i, x))
b = 0
for i in range(len(xs)):
    b += weigh(i, xs[i])
print(len(a), sum(a), b)
