import json

data = json.loads('{"users":[{"name":"Ali","age":30},{"name":"Ayse","age":25}]}')
users = data["users"]
for user in users:
    print(user["name"])
average = sum(user["age"] for user in users) // len(users)
print(json.dumps({"average_age": average, "count": len(users)}, separators=(",", ":")))
