#include <stdio.h>

int main(void) {
    int squares[5];
    int count = 0;
    for (int n = 1; n <= 10; n++) {
        if (n % 2 == 0) {
            squares[count++] = n * n;
        }
    }
    printf("[");
    for (int i = 0; i < count; i++) {
        printf(i ? ", %d" : "%d", squares[i]);
    }
    printf("]\n");
    return 0;
}
