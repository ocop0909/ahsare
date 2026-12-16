n = 2000
xs = [(i * 7919) % 2003 for i in range(n)]
for i in range(n):
    for j in range(n - 1 - i):
        if xs[j] > xs[j + 1]:
            t = xs[j]
            xs[j] = xs[j + 1]
            xs[j + 1] = t
print(xs[0], xs[n // 2], xs[n - 1])
