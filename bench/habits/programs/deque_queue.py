from collections import deque
q = deque([1, 2])
q.append(3)
q.appendleft(0)
first = q.popleft()
last = q.pop()
print(first, last, list(q), len(q))
