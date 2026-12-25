# Objects whose fields are numbers and texts, scored one by one: a method call per object,
# a function of the object, and a call on an object the loop does not walk.
class Item:
    def __init__(self, name, size, weight):
        self.name = name
        self.size = size
        self.weight = weight

    def score(self, k):
        h = 0
        for j in range(1500):
            h = (h * 31 + self.size + len(self.name) + j + k) % 1000003
        return h

def value(item):
    return item.score(1) + int(item.weight)

items = [Item("item" + str(i), i % 97, i * 0.25) for i in range(1500)]
ref = Item("ref", 7, 1.0)
a = sum([it.score(2) for it in items])
b = 0
for it in items:
    b += value(it)
c = sum([ref.score(k) for k in range(1500)])
print(a, b, c)
