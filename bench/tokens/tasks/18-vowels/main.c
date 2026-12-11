#include <ctype.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    const char *text = "Programming in Ahsare";
    int count = 0;
    for (const char *p = text; *p; p++) {
        if (strchr("aeiou", tolower((unsigned char)*p))) {
            count++;
        }
    }
    printf("%d vowels\n", count);
    return 0;
}
