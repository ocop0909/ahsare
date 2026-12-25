# An endless generator of primes handed to a function that takes the first values.
def primes():
    found = []
    n = 2
    while True:
        if all(n % p for p in found if p * p <= n):
            found.append(n)
            yield n
        n += 1
def take(g, k):
    out = []
    for x in g:
        out.append(x)
        if len(out) == k:
            break
    return out
ps = take(primes(), 3000)
print(ps[-1], sum(ps))
sq = sum(x * x for x in range(500000) if x % 3)
print(sq)
