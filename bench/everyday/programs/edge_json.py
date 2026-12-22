import json
d = {"b": [1, {"x": None}], "a": "q\"é\n", "c": {}, "e": [], 3: 1.0, "t": True}
print(json.dumps(d, indent=2)); print(json.dumps(d, indent=2, ensure_ascii=False).count("é"))
print(json.dumps(d, separators=(",", ":"))); print(json.dumps({"z": 1, "y": {"b": 1, "a": 2}}, sort_keys=True, indent=1))
print(json.loads('{"a": [1, 2.0, "x", null, false]}'), json.dumps((1, 2)), json.dumps("a/b"), json.dumps(1e100), json.dumps(0.1))
try:
    json.loads("{oops}")
except json.JSONDecodeError:
    print("bad")
