class Account {
  constructor(owner, balance) {
    this.owner = owner;
    this.balance = balance;
  }

  deposit(amount) {
    this.balance += amount;
    console.log(`Deposited ${amount}, balance ${this.balance}`);
  }

  withdraw(amount) {
    if (amount > this.balance) {
      console.log(`Insufficient funds for ${amount}, balance ${this.balance}`);
    } else {
      this.balance -= amount;
      console.log(`Withdrew ${amount}, balance ${this.balance}`);
    }
  }
}

const acc = new Account("Ayse", 100);
acc.deposit(50);
acc.withdraw(30);
acc.withdraw(500);
