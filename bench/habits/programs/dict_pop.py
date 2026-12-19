d = {"a": 1, "b": 2, "c": 3}
x = d.pop("a")
k = "b"
y = d.pop(k)
z = d.pop("zz", 0)
print(x, y, z, d)
