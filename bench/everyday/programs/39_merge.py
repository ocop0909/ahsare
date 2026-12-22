import json, copy
base = {"a": {"b": 1, "c": [1, 2]}, "d": 0}
over = {"a": {"b": 2}, "e": True}
def merge(x, y):
    out = copy.deepcopy(x)
    for k, v in y.items():
        if isinstance(v, dict) and isinstance(out.get(k), dict):
            out[k] = merge(out[k], v)
        else:
            out[k] = v
    return out
print(json.dumps(merge(base, over), sort_keys=True))
print(json.dumps(base))
