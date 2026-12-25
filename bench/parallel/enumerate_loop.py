# A loop over a list with enumerate whose call works on the item: each reading is scored on
# its own and kept with its place.
def score(n):
    h = 0
    for k in range(400):
        h = (h * 31 + n + k) % 1000003
    return h

readings = list(range(30000))
scored = []
for i, r in enumerate(readings):
    scored.append(score(r))
print(len(scored), sum(scored), max(scored))
