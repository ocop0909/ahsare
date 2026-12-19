def add(a, b):
    return a + b
def sub(a, b):
    return a - b
ops = {"+": add, "-": sub}
print(ops["+"](2, 3), ops["-"](2, 3))
