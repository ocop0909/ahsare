xs = [{"n": 3}, {"n": 1}]
print(max(xs, key=lambda x: x["n"])["n"])
print(min(xs, key=lambda x: x["n"])["n"])
