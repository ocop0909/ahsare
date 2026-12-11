#include <stdio.h>
#include <stdlib.h>

static int ascending(const void *a, const void *b) { return *(const int *)a - *(const int *)b; }

int main(void) {
    int xs[] = {5, 2, 9, 1, 5, 6};
    int n = sizeof xs / sizeof xs[0];
    qsort(xs, n, sizeof xs[0], ascending);
    printf("[");
    for (int i = 0; i < n; i++) {
        printf(i ? ", %d" : "%d", xs[i]);
    }
    printf("]\n");
    return 0;
}
