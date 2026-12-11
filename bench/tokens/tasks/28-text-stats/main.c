#include <ctype.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    const char *text = "a b\nc d e\nf";
    int lines = 1, words = 0;
    int in_word = 0;
    for (const char *p = text; *p; p++) {
        if (*p == '\n') {
            lines++;
        }
        if (isspace((unsigned char)*p)) {
            in_word = 0;
        } else if (!in_word) {
            in_word = 1;
            words++;
        }
    }
    printf("lines=%d words=%d chars=%zu\n", lines, words, strlen(text));
    return 0;
}
