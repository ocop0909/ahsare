def f(n):
    ops = {"add": lambda a, b: a + b, "sub": lambda a, b: a - b}
    names = ["add", "sub", "add"]
    s = 0
    for i in range(n):
        s = ops[names[i % 3]](s, i % 5)
    return s
print(f(1000000))
