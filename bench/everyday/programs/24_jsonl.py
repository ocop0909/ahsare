import json
rows = [{"id": i, "ok": i % 2 == 0, "score": i / 4} for i in range(5)]
with open("x.jsonl", "w") as f:
    for r in rows:
        f.write(json.dumps(r) + "\n")
back = [json.loads(line) for line in open("x.jsonl") if line.strip()]
print(back == rows, sum(r["score"] for r in back if r["ok"]))
json.dump({"rows": back[:1]}, open("y.json", "w"), indent=4)
print(open("y.json").read())
