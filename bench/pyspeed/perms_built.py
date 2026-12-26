# The 40,320 orders of eight numbers built by a recursive function, as written by hand:
# each order is a one-item list joined to an order of the rest, the rest cut out by slices.
def perms(xs):
    if len(xs) <= 1:
        return [xs]
    out = []
    for i in range(len(xs)):
        for p in perms(xs[:i] + xs[i + 1:]):
            out.append([xs[i]] + p)
    return out


ps = perms(list(range(8)))
print(len(ps), ps[0], ps[-1], sum(p[3] for p in ps))
