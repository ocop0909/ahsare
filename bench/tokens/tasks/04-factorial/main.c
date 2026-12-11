#include <stdio.h>

unsigned long long factorial(unsigned n) { return n <= 1 ? 1 : n * factorial(n - 1); }

int main(void) {
    unsigned ns[] = {10, 20};
    for (int i = 0; i < 2; i++) {
        printf("%u! = %llu\n", ns[i], factorial(ns[i]));
    }
    return 0;
}
