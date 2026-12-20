import json
data = json.loads('{"b": 1, "a": {"y": 2, "x": 3}}')
data["c"] = [1, 2]
print(list(data), json.dumps(data))
