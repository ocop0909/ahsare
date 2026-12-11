#include <stdio.h>

int main(void) {
    long a = 0, b = 1;
    for (int i = 0; i < 12; i++) {
        printf("%ld\n", a);
        long next = a + b;
        a = b;
        b = next;
    }
    return 0;
}
