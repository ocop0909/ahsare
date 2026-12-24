# A memo emptied with clear() before each of 3,000 rounds of a recursion that fills it.
memo = {}
def ways(n):
    if n <= 1:
        return 1
    if n in memo:
        return memo[n]
    r = ways(n - 1) + ways(n - 2)
    memo[n] = r
    return r
t = 0
for k in range(3000):
    memo.clear()
    t += ways(60) % 1000
print(t)
