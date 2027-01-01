/* Bytes of a text that are in a set, found many at a time. */
typedef uint8_t saanru_v16 __attribute__((vector_size(16)));
typedef uint64_t saanru_v2 __attribute__((vector_size(16)));

/* A bit for each byte of `hit`, which are all 0 or 255: one bit stays of each byte, and the
   product has the sum of the bytes at its top. */
static inline uint64_t saanru_bits(uint64_t hit) { return (hit & UINT64_C(0x8040201008040201)) * UINT64_C(0x0101010101010101) >> 56; }

/* A bit for each of the 64 bytes at `p` that is one of the `n` in `set`, a multiple of four. */
static inline uint64_t saanru_hits(const char* p, const saanru_v16* set, int64_t n) {
    uint64_t bits = 0;
    for (int part = 0; part < 4; part++) {
        saanru_v16 v, hit = { 0 };
        memcpy(&v, p + 16 * part, 16);
        for (int64_t k = 0; k < n; k += 4)
            hit |= (saanru_v16)(v == set[k]) | (saanru_v16)(v == set[k + 1]) | (saanru_v16)(v == set[k + 2]) | (saanru_v16)(v == set[k + 3]);
        uint64_t half[2];
        memcpy(half, &hit, 16);
        for (int h = 0; h < 2; h++) bits |= saanru_bits(half[h]) << (16 * part + 8 * h);
    }
    return bits;
}

/* The same for those from `i` on that are before `to`. */
static inline uint64_t saanru_hits_before(const char* s, int64_t i, int64_t to, const saanru_v16* set, int64_t n) {
    if (to - i >= 64) return saanru_hits(s + i, set, n);
    char last[64] = { 0 };
    memcpy(last, s + i, (size_t)(to - i));
    return saanru_hits(last, set, n) & ((UINT64_C(1) << (to - i)) - 1);
}

/* Where the bytes of `s` from `from` to `to` are that are in `bytes`, and how many. */
static int64_t* saanru_positions_of(saanru_str s, saanru_str bytes, int64_t from, int64_t to, int64_t* count) {
    saanru_v16 set[256];
    bool known[256] = { false };
    int64_t n = 0, all = 0, at = 0;
    *count = 0;
    if (from >= to) return NULL;
    for (int64_t i = 0; i < bytes.len; i++) {
        uint8_t b = (uint8_t)bytes.ptr[i];
        if (!known[b]) set[n++] = (saanru_v16){ 0 } + b;
        known[b] = true;
    }
    for (; n % 4; n++) set[n] = set[0];
    if (from < 0) from = 0;
    if (to > s.len) to = s.len;
    /* They are counted before there is a place for them. Of a short text, what was seen stays. */
    uint64_t seen[256];
    bool stays = to - from <= (int64_t)(64 * (sizeof seen / sizeof *seen));
    for (int64_t i = from; n && i < to; i += 64) {
        uint64_t bits = saanru_hits_before(s.ptr, i, to, set, n);
        all += __builtin_popcountll(bits);
        if (stays) seen[(i - from) / 64] = bits;
    }
    *count = all;
    if (all == 0) return NULL;
    int64_t* out = (int64_t*)saanru_hdr_alloc(all * (int64_t)sizeof *out);
    for (int64_t i = from; at < all; i += 64) {
        uint64_t bits = stays ? seen[(i - from) / 64] : saanru_hits_before(s.ptr, i, to, set, n);
        int64_t end = at + __builtin_popcountll(bits);
        /* Eight at a time, where there is room for more than there are: nobody can foresee
           how many the next block has. */
        if (all - at >= 64)
            for (int64_t k = at; k < end; k += 8)
#pragma GCC unroll 8
                for (int j = 0; j < 8; j++) {
                    out[k + j] = i + __builtin_ctzll(bits | UINT64_C(1) << 63);
                    bits &= bits - 1;
                }
        else
            for (int64_t k = at; k < end; k++, bits &= bits - 1) out[k] = i + __builtin_ctzll(bits);
        at = end;
    }
    return out;
}

/* A list of `from` plus the place of each bit. */
static int64_t* saanru_positions_in(uint64_t bits, int64_t from, int64_t* count) {
    int64_t n = *count = __builtin_popcountll(bits);
    int64_t* out = (int64_t*)saanru_hdr_alloc(n * (int64_t)sizeof *out);
    for (int64_t i = 0; i < n; i++, bits &= bits - 1) out[i] = from + __builtin_ctzll(bits);
    return out;
}

/* The same. A part of at most 32 bytes, such as a word or a field, mostly has none of them, and
   that is soon seen: two pieces of 16, 8 or 4 bytes that may overlap have all of it. */
static inline int64_t* saanru_positions(saanru_str s, saanru_str bytes, int64_t from, int64_t to, int64_t* count) {
    *count = 0;
    if (from >= to) return NULL;
    if (from < 0 || to > s.len || to - from > 32) return saanru_positions_of(s, bytes, from, to, count);
    const char* p = s.ptr + from;
    int64_t n = to - from;
    saanru_v16 a, b, hit_a = { 0 }, hit_b = { 0 };
    uint64_t half[2], other[2];
    if (n >= 16) {
        memcpy(&a, p, 16);
        memcpy(&b, p + n - 16, 16);
    } else {
        uint64_t first, last;
        if (n >= 8) {
            memcpy(&first, p, 8);
            memcpy(&last, p + n - 8, 8);
        } else if (n >= 4) {
            uint32_t x, y;
            memcpy(&x, p, 4);
            memcpy(&y, p + n - 4, 4);
            first = x | (uint64_t)x << 32;
            last = y | (uint64_t)y << 32;
        } else {
            uint8_t x[4] = { (uint8_t)p[0], (uint8_t)p[n / 2], (uint8_t)p[n - 1], (uint8_t)p[0] };
            first = last = (x[0] | (uint64_t)x[1] << 8 | (uint64_t)x[2] << 16 | (uint64_t)x[3] << 24) * UINT64_C(0x100000001);
        }
        a = b = (saanru_v16)(saanru_v2){ first, last };
    }
    for (int64_t k = 0; k < bytes.len; k++) {
        saanru_v16 want = (saanru_v16){ 0 } + (uint8_t)bytes.ptr[k];
        hit_a |= (saanru_v16)(a == want);
        hit_b |= (saanru_v16)(b == want);
    }
    saanru_v16 any = hit_a | hit_b;
    memcpy(half, &any, 16);
    if (__builtin_expect((half[0] | half[1]) == 0, 1)) return NULL;
    memcpy(half, &hit_a, 16);
    memcpy(other, &hit_b, 16);
    uint64_t bits = n >= 16 ? saanru_bits(half[0]) | saanru_bits(half[1]) << 8 | (saanru_bits(other[0]) | saanru_bits(other[1]) << 8) << (n - 16)
        : n >= 8 ? saanru_bits(half[0]) | saanru_bits(half[1]) << (n - 8)
        : n >= 4 ? (saanru_bits(half[0]) & 15) | (saanru_bits(half[1]) & 15) << (n - 4)
        : saanru_bits(half[0]) & ((UINT64_C(1) << n) - 1);
    return saanru_positions_in(bits, from, count);
}
