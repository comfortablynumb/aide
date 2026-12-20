#include <stdio.h>

#include "stats.h"

int main(void) {
    double samples[] = {3.5, 9.25, 1.0, 7.75};
    size_t count = sizeof(samples) / sizeof(samples[0]);

    printf("mean    = %.3f\n", mean(samples, count));
    printf("largest = %.3f\n", largest(samples, count));
    return 0;
}
