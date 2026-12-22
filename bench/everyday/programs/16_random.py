import random, time, math
random.seed(1)
x = [random.randint(1, 6) for _ in range(5)]
assert all(1 <= v <= 6 for v in x)
t = time.time()
assert time.time() - t < 1
print(math.gcd(12, 18), math.pi, math.isclose(0.1+0.2, 0.3))
