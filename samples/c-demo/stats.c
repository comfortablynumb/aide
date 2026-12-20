#include "stats.h"

double mean(const double *values, size_t count) {
    double total = 0.0;

    if (count == 0) {
        return 0.0;
    }

    for (size_t i = 0; i < count; i++) {
        total += values[i];
    }

    return total / (double)count;
}

double largest(const double *values, size_t count) {
    double best = count > 0 ? values[0] : 0.0;

    for (size_t i = 1; i < count; i++) {
        if (values[i] > best) {
            best = values[i];
        }
    }

    return best;
}
