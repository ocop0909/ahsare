#include <stdio.h>

int main(void) {
    int pairs[][2] = {{10, 2}, {5, 0}, {9, 3}};
    for (int i = 0; i < 3; i++) {
        int a = pairs[i][0], b = pairs[i][1];
        if (b == 0) {
            printf("%d / %d = error: division by zero\n", a, b);
        } else {
            printf("%d / %d = %d\n", a, b, a / b);
        }
    }
    return 0;
}
