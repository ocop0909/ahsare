#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(void) {
    char text[] = "name,qty\napple,3\npear,5\nplum,2";
    int total = 0;
    strtok(text, "\n");
    for (char *line = strtok(NULL, "\n"); line != NULL; line = strtok(NULL, "\n")) {
        char *comma = strchr(line, ',');
        *comma = '\0';
        total += atoi(comma + 1);
        printf("%s: %s\n", line, comma + 1);
    }
    printf("total: %d\n", total);
    return 0;
}
