def f(n):
    d = {}
    for i in range(n):
        k = str(i % 100)
        d[k] = d.get(k, 0) + 1
    return len(d)
print(f(500000))
