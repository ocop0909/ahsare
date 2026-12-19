class Account:
    def __init__(self, owner, balance):
        self.owner = owner
        self.balance = balance

    def deposit(self, amount):
        self.balance += amount

    def summary(self):
        return f"{self.owner}: {self.balance}"

a = Account("ada", 10)
b = Account("bob", 0)
a.deposit(5)
print(a.summary(), b.summary())
