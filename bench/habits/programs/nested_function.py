def outer(xs):
    def keep(x):
        return x % 2 == 0
    return [x for x in xs if keep(x)]
print(outer([1, 2, 3, 4]))
