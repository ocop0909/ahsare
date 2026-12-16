from collections import deque
rows = [line for line in open("maze.txt").read().split("\n") if line]
start = end = None
for r, row in enumerate(rows):
    for c, ch in enumerate(row):
        if ch == "S": start = (r, c)
        if ch == "E": end = (r, c)
dist = {start: 0}
queue = deque([start])
while queue:
    r, c = queue.popleft()
    for dr, dc in ((1, 0), (-1, 0), (0, 1), (0, -1)):
        nr, nc = r + dr, c + dc
        if 0 <= nr < len(rows) and 0 <= nc < len(rows[nr]) and rows[nr][nc] != "#" and (nr, nc) not in dist:
            dist[(nr, nc)] = dist[(r, c)] + 1
            queue.append((nr, nc))
print(f"steps={dist[end] if end in dist else 'none'}")
print(f"reachable={len(dist)}")
