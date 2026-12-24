# Three million elements whose item is a small sum, worked out on every core.
def f(i):
    return i * i + 1
xs = [f(i) for i in range(3000000)]
print(sum(xs))
