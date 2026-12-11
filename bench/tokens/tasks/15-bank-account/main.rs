struct Account {
    owner: String,
    balance: u32,
}

impl Account {
    fn deposit(&mut self, amount: u32) {
        self.balance += amount;
        println!("Deposited {amount}, balance {}", self.balance);
    }

    fn withdraw(&mut self, amount: u32) {
        if amount > self.balance {
            println!("Insufficient funds for {amount}, balance {}", self.balance);
        } else {
            self.balance -= amount;
            println!("Withdrew {amount}, balance {}", self.balance);
        }
    }
}

fn main() {
    let mut acc = Account {
        owner: "Ayse".to_string(),
        balance: 100,
    };
    acc.deposit(50);
    acc.withdraw(30);
    acc.withdraw(500);
}
