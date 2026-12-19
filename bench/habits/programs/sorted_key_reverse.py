rows = [("a", 2), ("b", 5), ("c", 2)]
for name, n in sorted(rows, key=lambda r: r[1], reverse=True):
    print(name, n)
