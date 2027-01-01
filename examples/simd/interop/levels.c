/* Unsigned 8-bit image samples. Saturated addition is exact. */
#include <stdint.h>
#if defined(__ARM_NEON)
#include <arm_neon.h>
#elif defined(__SSE2__)
#include <emmintrin.h>
#endif

void kl_brighten(uint8_t *values, int64_t n, uint8_t amount) {
    int64_t i = 0;
#if defined(__ARM_NEON)
    uint8x16_t gain = vdupq_n_u8(amount);
    for (; i <= n - 16; i += 16) vst1q_u8(values+i, vqaddq_u8(vld1q_u8(values+i), gain));
#elif defined(__SSE2__)
    __m128i gain = _mm_set1_epi8((char)amount);
    for (; i <= n - 16; i += 16) {
        __m128i v = _mm_loadu_si128((const __m128i *)(values+i));
        _mm_storeu_si128((__m128i *)(values+i), _mm_adds_epu8(v, gain));
    }
#endif
    for (; i < n; i++) {
        unsigned v = values[i] + amount;
        values[i] = (uint8_t)(v > 255 ? 255 : v);
    }
}
