nums = [1, 2, 3]
sq = list(map(lambda n: n * n, nums))
ev = list(filter(lambda n: n % 2 == 0, nums))
print(sq, ev)
