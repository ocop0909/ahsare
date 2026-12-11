#include <ctype.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    const char *words[] = {"alpha", "beta", "gamma"};
    char joined[64] = "";
    for (int i = 0; i < 3; i++) {
        if (i > 0) {
            strcat(joined, ", ");
        }
        strcat(joined, words[i]);
    }
    puts(joined);
    for (char *p = joined; *p; p++) {
        *p = (char)toupper((unsigned char)*p);
    }
    puts(joined);
    return 0;
}
