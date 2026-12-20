xs = list(range(8))
xs[2:5] = ["a", "b"]
xs[::3] = [0, 0, 0]
del xs[-2:]
print(xs)
