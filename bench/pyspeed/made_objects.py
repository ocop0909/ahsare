# Objects made by their methods, and an object's field set to a new object, in loops.
class Vec:
    def __init__(self, x, y):
        self.x = x
        self.y = y
    def plus(self, o):
        return Vec(self.x + o.x, self.y + o.y)
v = Vec(0, 0)
w = Vec(1, 2)
for i in range(200000):
    v = v.plus(w)
print(v.x, v.y)

class Vec2:
    def __init__(self, x, y):
        self.x = x
        self.y = y
class Body:
    def __init__(self, p):
        self.p = p
    def step(self):
        self.p = Vec2(self.p.x + 1, self.p.y + 2)
bs = [Body(Vec2(i, i)) for i in range(200)]
for t in range(1000):
    for b in bs:
        b.step()
print(sum(b.p.x for b in bs))
