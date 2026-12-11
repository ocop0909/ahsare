#include <stdio.h>

struct item {
    const char *name;
    int price;
    int qty;
};

int main(void) {
    struct item cart[] = {{"apple", 50, 3}, {"bread", 225, 1}, {"milk", 120, 2}};
    int total = 0;
    for (int i = 0; i < 3; i++) {
        int line = cart[i].price * cart[i].qty;
        total += line;
        printf("%s x%d = %d\n", cart[i].name, cart[i].qty, line);
    }
    printf("Total: %d\n", total);
    return 0;
}
