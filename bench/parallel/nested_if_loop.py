# Loops whose call sits under an `if` inside an `if`, and on the `else` side of an `if`:
# each reading is scored only where the checks before it hold.
def score(n):
    h = 0
    for k in range(400):
        h = (h * 31 + n + k) % 1000003
    return h

readings = list(range(30000))
kept = []
for r in readings:
    if r % 2 == 0:
        if r % 3 != 1:
            kept.append(score(r))
total = 0
skipped = 0
for r in range(30000):
    if r % 5 == 0:
        skipped += 1
    else:
        total += score(r)
print(len(kept), sum(kept), total, skipped)
