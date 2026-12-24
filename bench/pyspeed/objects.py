# Objects of a class made in a comprehension, then a method of each called.
class P:
    def __init__(self, x, y):
        self.x = x
        self.y = y
    def norm(self):
        return self.x * self.x + self.y * self.y
ps = [P(i, i + 1) for i in range(200000)]
print(sum(p.norm() for p in ps))
