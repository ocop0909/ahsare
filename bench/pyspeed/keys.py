# The largest and smallest by a key, and a sort by one, as models write them.
data = [(i * 7919) % 100003 for i in range(300000)]
top = sorted(data, key=lambda x: -x)[:5]
total = sum(x * x for x in data if x % 2)
print(top, total, max(data, key=lambda x: x % 1000))
