import itertools as it
from functools import reduce, partial
import operator
print([list(x) for x in it.combinations("abcd", 3)], len(list(it.permutations(range(5), 2))))
print([(k, len(list(g))) for k, g in it.groupby("aabbbc")] == [("a", 2), ("b", 3), ("c", 1)])
print(reduce(lambda a, b: a * b, [1, 2, 3, 4]), reduce(lambda a, b: a + b, [], 7))
print([list(x) for x in it.product([0, 1], repeat=2)], [list(x) for x in it.zip_longest([1, 2], [3], fillvalue=0)])
print(list(it.accumulate([3, 1, 2], max)), list(it.takewhile(lambda x: x < 3, [1, 2, 3, 1])), list(it.dropwhile(lambda x: x < 3, [1, 3, 1])))
print(list(it.islice(range(10), 2, 8, 3)), list(it.chain.from_iterable([[1], [2, 3]])), list(it.repeat(7, 2)))
