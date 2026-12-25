# A walk of a graph whose steps from each node are written out as a tuple, as Python
# programmers write them: `for w in (a, b, c):`.
def bfs(n):
    seen = {0}
    frontier = [0]
    steps = 0
    while frontier:
        nxt = []
        for v in frontier:
            for w in (v * 2 % n, (v + 7) % n, (v * 3 + 1) % n):
                if w not in seen:
                    seen.add(w)
                    nxt.append(w)
        frontier = nxt
        steps += 1
    return len(seen), steps
print(bfs(400009))
