#ifndef STATS_H
#define STATS_H

#include <stddef.h>

/* Arithmetic mean of `count` values; 0 for an empty array. */
double mean(const double *values, size_t count);

/* Largest of `count` values; 0 for an empty array. */
double largest(const double *values, size_t count);

#endif
