#include <stdio.h>
#include <stdint.h>

int main(void) {
    int64_t n = 2000000;
    int64_t sum = 0;
    for (int64_t i = 0; i < n; i++) {
        sum += i;
    }
    printf("%lld\n", (long long)sum);
    return 0;
}
