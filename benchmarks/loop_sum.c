#include <stdio.h>
#include <stdint.h>

int main(void) {
    int64_t n = 20000000;
    int64_t x = 12345;
    for (int64_t i = 0; i < n; i++) {
        x = (x * 31 + 7) % 1000003;
    }
    printf("%lld\n", (long long)x);
    return 0;
}
