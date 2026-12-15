import heapq, json
deps = json.load(open("deps.json"))
targets = set(deps)
for ds in deps.values():
    targets.update(ds)
need = {t: set(deps.get(t, [])) for t in targets}
users = {t: [] for t in targets}
for t, ds in need.items():
    for d in ds:
        users[d].append(t)
missing = {t: len(ds) for t, ds in need.items()}
level = {}
ready = [t for t in targets if missing[t] == 0]
heapq.heapify(ready)
while ready:
    t = heapq.heappop(ready)
    level[t] = 1 + max((level[d] for d in need[t]), default=-1)
    print(t, level[t])
    for u in users[t]:
        missing[u] -= 1
        if missing[u] == 0:
            heapq.heappush(ready, u)
stuck = sorted(t for t in targets if t not in level)
print("stuck: " + (" ".join(stuck) if stuck else "none"))
