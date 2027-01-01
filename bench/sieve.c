#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <stdbool.h>
int main(void) { int64_t n = 20000000, count = 0; size_t cap = 0, len = 0; bool *c = NULL;
  for (int64_t i = 0; i < n; i++) { if (len == cap) { cap = cap ? cap * 2 : 8; c = realloc(c, cap); if (!c) return 1; } c[len++] = false; }
  for (int64_t i = 2; i < n; i++) { if (c[i]) continue; count++; for (int64_t j = i * i; j < n; j += i) c[j] = true; }
  printf("%ld\n", count); free(c); }
