def find(xs, v):
    for i, x in enumerate(xs):
        if x == v:
            return i
    return None
print(find([5, 6], 6), find([5, 6], 9) is None)
