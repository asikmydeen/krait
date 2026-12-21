#include <stdio.h>
#include <stdint.h>
#include <stdbool.h>

int main(void) {
    int64_t n = 4000000;
    static bool flags[4000000];
    for (int64_t i = 0; i < n; i++) flags[i] = true;
    int64_t count = 0;
    for (int64_t i = 2; i < n; i++) {
        if (flags[i]) {
            count++;
            for (int64_t j = i * i; j < n; j += i) flags[j] = false;
        }
    }
    printf("%lld\n", (long long)count);
    return 0;
}
