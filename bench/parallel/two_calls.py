# More than one call in the expression a loop works on: each pair of points scored twice,
# and a sum of two calls on each element.
class Point:
    def __init__(self, x, y):
        self.x = x
        self.y = y

def cost(p):
    h = 0
    for k in range(1500):
        h = (h * 31 + p.x * 3 + p.y + k) % 1000003
    return h

pairs = [[Point(i, i % 17), Point(i + 1, i % 5)] for i in range(1500)]
total = []
for pr in pairs:
    total.append(cost(pr[0]) + cost(pr[1]))
print(len(total), sum(total))
