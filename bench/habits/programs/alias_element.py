groups = {}
for word in ["apple", "avocado", "banana", "blueberry", "cherry"]:
    bucket = groups.get(word[0])
    if bucket is None:
        bucket = groups[word[0]] = []
    bucket.append(word)
print(groups)
table = {"x": [0, 0]}
row = table["x"]
row[1] += 5
print(table)
