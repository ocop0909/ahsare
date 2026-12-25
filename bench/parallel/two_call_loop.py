# A loop that makes one call on one side of an `if` and another call on the other side:
# orders are priced by weight or by distance.
def by_weight(n):
    h = 0
    for k in range(400):
        h = (h * 31 + n + k) % 1000003
    return h

def by_distance(n):
    h = 7
    for k in range(300):
        h = (h * 17 + n * 3 + k) % 1000033
    return h

orders = list(range(30000))
prices = []
for o in orders:
    if o % 3 == 0:
        prices.append(by_weight(o))
    else:
        prices.append(by_distance(o))
print(len(prices), sum(prices), max(prices))
