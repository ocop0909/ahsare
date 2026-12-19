stock = {"pen": 2, "ink": 0, "pad": 5}
for name in ["ink", "pad"]:
    left = stock.pop(name)
    print(name, left)
print(len(stock))
