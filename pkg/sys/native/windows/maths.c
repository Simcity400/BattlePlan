#include <math.h>
#include <stdint.h>

float sys_powif(float x, int32_t n) { return powf(x, (float)n); }
double sys_powi(double x, int32_t n) { return pow(x, (double)n); }
double sys_cbrt(double x) { return cbrt(x); }
