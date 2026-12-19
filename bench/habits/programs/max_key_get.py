d = {"a": 3, "b": 1}
print(max(d, key=d.get), list(d.keys()), sum(d.values()))
