class Account:
    def __init__(self, owner, balance):
        self.owner = owner
        self.balance = balance

    def deposit(self, amount):
        self.balance += amount
        print(f"Deposited {amount}, balance {self.balance}")

    def withdraw(self, amount):
        if amount > self.balance:
            print(f"Insufficient funds for {amount}, balance {self.balance}")
        else:
            self.balance -= amount
            print(f"Withdrew {amount}, balance {self.balance}")


acc = Account("Ayse", 100)
acc.deposit(50)
acc.withdraw(30)
acc.withdraw(500)
