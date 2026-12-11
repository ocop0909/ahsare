#include <stdio.h>

char grade(int score) {
    if (score >= 90) {
        return 'A';
    } else if (score >= 80) {
        return 'B';
    } else if (score >= 70) {
        return 'C';
    } else if (score >= 60) {
        return 'D';
    }
    return 'F';
}

int main(void) {
    int scores[] = {95, 82, 67, 45};
    for (int i = 0; i < 4; i++) {
        printf("%d: %c\n", scores[i], grade(scores[i]));
    }
    return 0;
}
