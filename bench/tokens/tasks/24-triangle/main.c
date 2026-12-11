#include <stdio.h>

int main(void) {
    for (int i = 1; i <= 4; i++) {
        for (int j = 0; j < i; j++) {
            putchar('*');
        }
        putchar('\n');
    }
    return 0;
}
