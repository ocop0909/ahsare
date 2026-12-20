def running():
    total = 0
    def add(v):
        nonlocal total
        total += v
        return total
    return add
acc = running()
acc(5)
print(acc(7))
