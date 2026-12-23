#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

int main(void) {
    const int64_t n = 4000000;
    uint8_t *b = calloc(n, sizeof(*b));
    if (!b) return 1;
    for (int64_t i = 0; i < n; ++i) b[i] = i % 251;
    int64_t total = 0;
    for (int64_t i = n; i > 0; --i) total += b[i - 1];
    printf("%lld\n", (long long)total);
    free(b);
}
