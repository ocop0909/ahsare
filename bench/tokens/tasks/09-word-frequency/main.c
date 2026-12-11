#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct entry {
    const char *word;
    int count;
};

static int by_word(const void *a, const void *b) {
    return strcmp(((const struct entry *)a)->word, ((const struct entry *)b)->word);
}

int main(void) {
    char text[] = "the quick brown fox jumps over the lazy dog the fox";
    struct entry entries[16];
    int n = 0;
    for (char *word = strtok(text, " "); word != NULL; word = strtok(NULL, " ")) {
        int i = 0;
        while (i < n && strcmp(entries[i].word, word) != 0) {
            i++;
        }
        if (i == n) {
            entries[n++] = (struct entry){word, 0};
        }
        entries[i].count++;
    }
    qsort(entries, n, sizeof entries[0], by_word);
    for (int i = 0; i < n; i++) {
        printf("%s: %d\n", entries[i].word, entries[i].count);
    }
    return 0;
}
