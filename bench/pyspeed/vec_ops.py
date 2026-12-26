# Bodies moved by vectors of a class with __add__ and __mul__.
class Vec:
    __slots__ = ("x", "y")
    def __init__(self, x, y):
        self.x = x
        self.y = y
    def __add__(self, o):
        return Vec(self.x + o.x, self.y + o.y)
    def __mul__(self, k):
        return Vec(self.x * k, self.y * k)
    def norm2(self):
        return self.x * self.x + self.y * self.y
class Body:
    def __init__(self, p, v):
        self.p = p
        self.v = v
    def step(self, dt):
        self.p = self.p + self.v * dt
bodies = [Body(Vec(i, -i), Vec(1, 0.5)) for i in range(200)]
for t in range(500):
    for b in bodies:
        b.step(0.01)
print(round(sum(b.p.norm2() for b in bodies), 3))
