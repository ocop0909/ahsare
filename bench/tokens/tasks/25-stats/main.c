#include <stdio.h>

int main(void) {
    int xs[] = {4, 8, 15, 16, 23, 42};
    int n = sizeof xs / sizeof xs[0];
    int min = xs[0], max = xs[0], total = 0;
    for (int i = 0; i < n; i++) {
        if (xs[i] < min) {
            min = xs[i];
        }
        if (xs[i] > max) {
            max = xs[i];
        }
        total += xs[i];
    }
    printf("min=%d max=%d avg=%d\n", min, max, total / n);
    return 0;
}
