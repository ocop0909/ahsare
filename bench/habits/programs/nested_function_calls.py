def total(xs, start=0):
    t = start
    for x in xs:
        t += x
    return t
print(total([1, 2, 3]), total([1, 2, 3], start=10), total(xs=[4]))
