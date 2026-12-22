from collections import defaultdict, deque
edges = [("a", "b"), ("b", "c"), ("a", "d"), ("d", "c"), ("c", "e")]
g = defaultdict(list)
indeg = defaultdict(int)
for u, v in edges:
    g[u].append(v)
    indeg[v] += 1
q = deque([n for n in list(g) if indeg[n] == 0])
order = []
while q:
    n = q.popleft()
    order.append(n)
    for m in g[n]:
        indeg[m] -= 1
        if indeg[m] == 0:
            q.append(m)
print(order)
