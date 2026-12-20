class Account:
    def __init__(self, name):
        self.name = name
        self.history = []

accounts = {"ann": Account("ann")}
acc = accounts["ann"]
acc.history.append(10)
same = acc
same.history.append(20)
print(accounts["ann"].history, acc.history)
