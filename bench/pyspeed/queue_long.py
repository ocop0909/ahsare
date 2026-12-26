# A deque of 50,000 items taken from the front, with items added at the back.
from collections import deque
q = deque(range(50000))
s = 0
while q:
    u = q.popleft()
    s += u
    if u % 2 == 0 and u < 30000:
        q.append(u + 1)
print(s)
