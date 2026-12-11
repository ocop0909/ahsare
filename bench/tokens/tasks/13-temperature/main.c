#include <stdio.h>

int main(void) {
    double cs[] = {-40, 0, 37, 100};
    for (int i = 0; i < 4; i++) {
        printf("%gC = %gF\n", cs[i], cs[i] * 9 / 5 + 32);
    }
    return 0;
}
