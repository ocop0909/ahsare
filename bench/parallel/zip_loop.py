# A loop over two lists side by side with zip whose call works on both items: each pair of
# readings is scored on its own.
def score(a, b):
    h = 0
    for k in range(400):
        h = (h * 31 + a + b + k) % 1000003
    return h

left = list(range(30000))
right = list(range(7, 30007))
scored = []
for a, b in zip(left, right):
    scored.append(score(a, b))
print(len(scored), sum(scored), max(scored))
