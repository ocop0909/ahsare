# A walk of a 400 by 400 grid with its four steps written out as tuples and the
# distances kept under (x, y) keys, as Python programmers write it.
from collections import deque
W, H = 400, 400
grid = [[(x * 7 + y * 13) % 11 == 0 for x in range(W)] for y in range(H)]
def bfs(sx, sy):
    dist = {(sx, sy): 0}
    q = deque([(sx, sy)])
    while q:
        x, y = q.popleft()
        d = dist[(x, y)]
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            nx, ny = x + dx, y + dy
            if 0 <= nx < W and 0 <= ny < H and not grid[ny][nx] and (nx, ny) not in dist:
                dist[(nx, ny)] = d + 1
                q.append((nx, ny))
    return len(dist), max(dist.values())
print(bfs(0, 1))
