# A count of partitions kept by @lru_cache over two whole-number arguments.
from functools import lru_cache
@lru_cache(maxsize=None)
def ways(n, k):
    if n == 0:
        return 1
    if n < 0 or k == 0:
        return 0
    return ways(n - k, k) + ways(n, k - 1)
print(ways(300, 300) % 1000000007)
