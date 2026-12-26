# A topological order of 50,000 nodes taken from a deque with popleft.
from collections import defaultdict, deque
g = defaultdict(list)
indeg = defaultdict(int)
N = 50000
for i in range(N):
    for j in (i * 2 + 1, i * 3 + 2):
        if j < N:
            g[i].append(j)
            indeg[j] += 1
q = deque(i for i in range(N) if indeg[i] == 0)
order = []
while q:
    u = q.popleft()
    order.append(u)
    for v in g[u]:
        indeg[v] -= 1
        if indeg[v] == 0:
            q.append(v)
print(len(order), order[:5], order[-1])
