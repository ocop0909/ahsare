groups = {}
for name, team in [("a", "x"), ("b", "y"), ("c", "x")]:
    if team not in groups:
        groups[team] = []
    groups[team].append(name)
print(groups)
