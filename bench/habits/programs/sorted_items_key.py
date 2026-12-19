d = {"a": 3, "b": 1}
for k, v in sorted(d.items(), key=lambda kv: kv[1]):
    print(k, v)
