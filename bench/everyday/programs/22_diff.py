import json
a = {"x": 1, "y": {"z": [1, 2]}, "n": None}
b = {"x": 2, "y": {"z": [1, 3]}}
def diff(p, a, b):
    if isinstance(a, dict) and isinstance(b, dict):
        for k in sorted(set(a) | set(b)):
            diff(f"{p}.{k}", a.get(k, "<none>"), b.get(k, "<none>"))
    elif a != b:
        print(p, json.dumps(a), "->", json.dumps(b))
diff("$", a, b)
