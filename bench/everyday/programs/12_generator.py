def chunks(xs, n):
    for i in range(0, len(xs), n):
        yield xs[i:i+n]
for c in chunks(list(range(7)), 3):
    print(c)
def fib():
    a, b = 0, 1
    while True:
        yield a
        a, b = b, a + b
for x in fib():
    if x > 30: break
    print(x, end=" ")
print()
print(sum(x*x for x in range(5)))
