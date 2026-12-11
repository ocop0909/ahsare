#include <stdio.h>

int main(void) {
    int a[2][2] = {{1, 2}, {3, 4}};
    int b[2][2] = {{5, 6}, {7, 8}};
    for (int i = 0; i < 2; i++) {
        for (int j = 0; j < 2; j++) {
            int cell = 0;
            for (int k = 0; k < 2; k++) {
                cell += a[i][k] * b[k][j];
            }
            printf(j ? " %d" : "%d", cell);
        }
        printf("\n");
    }
    return 0;
}
