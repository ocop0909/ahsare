def count(path):
    with open(path) as f:
        text = f.read()
    d = {}
    for w in text.split():
        d[w] = d.get(w, 0) + 1
    return d
counts = [count("data/" + str(i) + ".txt") for i in range(200)]
total = {}
for c in counts:
    for k, v in c.items():
        total[k] = total.get(k, 0) + v
top = sorted(total.items(), key=lambda kv: (-kv[1], kv[0]))[:3]
print(len(total), [list(t) for t in top])
