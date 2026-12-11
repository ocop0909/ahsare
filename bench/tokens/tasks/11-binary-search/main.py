from bisect import bisect_left


def index_of(xs, target):
    i = bisect_left(xs, target)
    return i if i < len(xs) and xs[i] == target else -1


xs = [1, 3, 5, 7, 9, 11, 13]
for target in (7, 4):
    print(f"{target} -> {index_of(xs, target)}")
