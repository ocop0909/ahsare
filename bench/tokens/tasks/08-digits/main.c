#include <stdio.h>

int main(void) {
    int n = 12345, sum = 0, reversed = 0;
    while (n > 0) {
        sum += n % 10;
        reversed = reversed * 10 + n % 10;
        n /= 10;
    }
    printf("sum=%d reversed=%d\n", sum, reversed);
    return 0;
}
