#include <stdio.h>

struct account {
    const char *owner;
    int balance;
};

void deposit(struct account *acc, int amount) {
    acc->balance += amount;
    printf("Deposited %d, balance %d\n", amount, acc->balance);
}

void withdraw(struct account *acc, int amount) {
    if (amount > acc->balance) {
        printf("Insufficient funds for %d, balance %d\n", amount, acc->balance);
    } else {
        acc->balance -= amount;
        printf("Withdrew %d, balance %d\n", amount, acc->balance);
    }
}

int main(void) {
    struct account acc = {"Ayse", 100};
    deposit(&acc, 50);
    withdraw(&acc, 30);
    withdraw(&acc, 500);
    return 0;
}
