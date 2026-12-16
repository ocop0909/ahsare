class P:
    __slots__ = ("x", "v")
    def __init__(self, x, v):
        self.x = x
        self.v = v
def move(p):
    p.x += p.v
    if p.x > 1000 or p.x < 0:
        p.v = -p.v
ps = [P(i % 1000, i % 7 - 3) for i in range(2000)]
for t in range(300):
    for i in range(len(ps)):
        move(ps[i])
total = 0
for p in ps:
    total += p.x
print(total)
