#include <stdio.h>

int gcd(int a, int b) { return b == 0 ? a : gcd(b, a % b); }

int main(void) {
    int pairs[][2] = {{12, 18}, {21, 6}, {17, 5}};
    for (int i = 0; i < 3; i++) {
        int a = pairs[i][0], b = pairs[i][1];
        int g = gcd(a, b);
        printf("gcd(%d, %d) = %d, lcm = %d\n", a, b, g, a * b / g);
    }
    return 0;
}
