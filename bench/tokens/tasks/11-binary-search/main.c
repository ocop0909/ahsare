#include <stdio.h>
#include <stdlib.h>

static int compare(const void *a, const void *b) { return *(const int *)a - *(const int *)b; }

int main(void) {
    int xs[] = {1, 3, 5, 7, 9, 11, 13};
    int targets[] = {7, 4};
    for (int i = 0; i < 2; i++) {
        int *found = bsearch(&targets[i], xs, 7, sizeof xs[0], compare);
        printf("%d -> %d\n", targets[i], found ? (int)(found - xs) : -1);
    }
    return 0;
}
