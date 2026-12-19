def twice(f, x):
    return f(f(x))
def inc(x):
    return x + 1
print(twice(inc, 5), twice(lambda v: v * 3, 2))
