# A map turned into another through its pairs, as a model often writes it.
prices = {"item" + str(i): i for i in range(300000)}
doubled = {name: price * 2 for name, price in prices.items() if price % 3 != 1}
print(len(doubled), doubled["item299999"])
