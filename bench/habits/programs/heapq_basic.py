import heapq
h = []
for v in [5, 1, 4]:
    heapq.heappush(h, v)
print(heapq.heappop(h), heapq.heappop(h), len(h))
