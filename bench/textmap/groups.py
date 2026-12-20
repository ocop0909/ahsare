groups = {}
for i in range(300000):
    key = f"g{i % 1000}"
    if key not in groups:
        groups[key] = []
    groups[key].append(i)
total = 0
longest = 0
for k, items in sorted(groups.items()):
    total += items[-1]
    if len(items) > longest:
        longest = len(items)
print(len(groups), total, longest)
