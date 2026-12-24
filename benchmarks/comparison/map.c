#include <stdint.h>
#include <stdio.h>

static uint32_t words[1048576];

static uint32_t transform(uint32_t x) {
#if defined(intensity)
    uint32_t green = (x >> 8) & 255;
    return green * green;
#elif defined(invert_byte)
    return 255 - (x & 255);
#elif defined(tone)
    uint32_t v = x % 65521;
    return v * v + 13;
#else
#error Missing workload
#endif
}

int main(void) {
    size_t n = fread(words, sizeof(*words), 1048576, stdin);
    if (ferror(stdin) || getchar() != EOF) return 1;
    for (size_t i = 0; i < n; ++i) words[i] = transform(words[i]);
    return fwrite(words, sizeof(*words), n, stdout) != n || fflush(stdout) != 0;
}
