import random
random.seed(42)
inside = 0
for _ in range(400000):
    x = random.random()
    y = random.random()
    if x * x + y * y <= 1.0:
        inside += 1
rolls = [0] * 7
for _ in range(200000):
    rolls[random.randint(1, 6)] += 1
deck = list(range(52))
firsts = 0
for _ in range(2000):
    random.shuffle(deck)
    firsts += deck[0]
walk = 0.0
for _ in range(50000):
    walk += random.gauss(0.0, 1.0)
names = ["ada", "bo", "cem", "dila", "efe"]
picked = {}
for _ in range(50000):
    n = random.choice(names)
    picked[n] = picked.get(n, 0) + 1
print(4.0 * inside / 400000, rolls[1:], firsts, round(walk, 6), sorted(picked.items()),
      random.sample(range(100), 5), random.uniform(1, 2), random.getrandbits(40))
