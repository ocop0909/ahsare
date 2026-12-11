#include <stdbool.h>
#include <stdio.h>
#include <string.h>

bool is_palindrome(const char *s) {
    for (size_t i = 0, j = strlen(s); i + 1 < j; i++, j--) {
        if (s[i] != s[j - 1]) {
            return false;
        }
    }
    return true;
}

int main(void) {
    const char *words[] = {"level", "hello", "racecar"};
    for (int i = 0; i < 3; i++) {
        printf("%s: %s\n", words[i], is_palindrome(words[i]) ? "yes" : "no");
    }
    return 0;
}
