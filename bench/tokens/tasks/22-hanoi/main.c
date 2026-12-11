#include <stdio.h>

void hanoi(int n, char src, char dst, char via) {
    if (n > 0) {
        hanoi(n - 1, src, via, dst);
        printf("Move disk %d from %c to %c\n", n, src, dst);
        hanoi(n - 1, via, dst, src);
    }
}

int main(void) {
    hanoi(3, 'A', 'C', 'B');
    return 0;
}
