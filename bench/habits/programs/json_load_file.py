import json
data = {"name": "ada", "scores": [3, 5]}
with open("data.json", "w") as f:
    json.dump(data, f)
with open("data.json") as f:
    back = json.load(f)
print(back["name"], sum(back["scores"]))
