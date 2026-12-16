def step(x, k):
    if x % 2 == 0:
        return x // 2 + k
    return x * 3 + 1
x = 7
total = 0
for i in range(1000000):
    x = step(x, i % 5) % 1000003
    total += x
print(total)
