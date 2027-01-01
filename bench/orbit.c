#include <stdio.h>
#include <math.h>
#include <stdint.h>
typedef struct { double x, y, vx, vy; } Body;
int main(void) { Body b = {1, 0, 0, 1};
  for (int64_t i = 0; i < 20000000; i++) { double d = b.x * b.x + b.y * b.y, r = sqrt(d) * d;
    b.vx -= b.x / r * 0.001; b.vy -= b.y / r * 0.001; b.x += b.vx * 0.001; b.y += b.vy * 0.001; }
  printf("%.16g\n", b.x); }
