#include <stdbool.h>
#include <stdio.h>

bool is_prime(int n) {
    if (n < 2) {
        return false;
    }
    for (int d = 2; d * d <= n; d++) {
        if (n % d == 0) {
            return false;
        }
    }
    return true;
}

int main(void) {
    int primes[100];
    int count = 0;
    for (int n = 2; n < 100; n++) {
        if (is_prime(n)) {
            primes[count++] = n;
        }
    }
    printf("%d primes:", count);
    for (int i = 0; i < count; i++) {
        printf(" %d", primes[i]);
    }
    printf("\n");
    return 0;
}
