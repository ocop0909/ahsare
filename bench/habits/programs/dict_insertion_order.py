scores = {"zoe": 3, "adam": 5}
scores["mia"] = 4
del scores["zoe"]
scores["zoe"] = 1
print(scores, list(scores))
for name, s in scores.items():
    print(name, s)
inv = {v: k for k, v in scores.items()}
print(inv)
