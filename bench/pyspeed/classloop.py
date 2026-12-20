class Account:
    def __init__(self, owner):
        self.owner = owner
        self.balance = 0
    def deposit(self, amount):
        self.balance += amount

def f(n):
    acc = Account("ayse")
    for i in range(n):
        acc.deposit(i % 7)
    return acc.balance
print(f(1000000))
