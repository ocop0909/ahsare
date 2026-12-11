#include <stdio.h>

int main(void) {
    long start = 27;
    long n = start, peak = start;
    int steps = 0;
    while (n != 1) {
        n = n % 2 == 0 ? n / 2 : 3 * n + 1;
        steps++;
        if (n > peak) {
            peak = n;
        }
    }
    printf("%ld: %d steps, peak %ld\n", start, steps, peak);
    return 0;
}
