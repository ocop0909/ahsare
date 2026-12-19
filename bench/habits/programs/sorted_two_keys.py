rows = [{"n": 2, "id": "b"}, {"n": 2, "id": "a"}, {"n": 5, "id": "c"}]
for r in sorted(rows, key=lambda r: (-r["n"], r["id"])):
    print(r["id"], r["n"])
