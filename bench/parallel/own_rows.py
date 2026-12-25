# Results collected in a list the block made for them, from rows that are lists and from
# objects: `out = []` then `out.append(f(x))` on every pass.
class Order:
    def __init__(self, code, qty):
        self.code = code
        self.qty = qty

def row_score(r):
    h = 0
    for k in range(1500):
        h = (h * 31 + r[0] + r[1] + len(r) + k) % 1000003
    return h

def order_score(o):
    h = 0
    for k in range(1500):
        h = (h * 31 + o.qty + len(o.code) + k) % 1000003
    return h

rows = [[i, i % 13, i * 2] for i in range(1500)]
orders = [Order("c" + str(i), i % 50) for i in range(1500)]
a = []
for r in rows:
    a.append(row_score(r))
b = {}
for o in orders:
    b[o.code] = order_score(o)
print(sum(a), sum(b.values()))
