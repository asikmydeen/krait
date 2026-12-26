/* `str_positions` looks at 64 bytes at a time. */
typedef uint8_t krait_v16 __attribute__((vector_size(16)));

/* A bit for each of the 64 bytes at `p` that is one of the `n` in `set`, a multiple of four. */
static inline uint64_t krait_hits(const char* p, const krait_v16* set, int64_t n) {
    uint64_t bits = 0;
    for (int part = 0; part < 4; part++) {
        krait_v16 v, hit = { 0 };
        memcpy(&v, p + 16 * part, 16);
        for (int64_t k = 0; k < n; k += 4)
            hit |= (krait_v16)(v == set[k]) | (krait_v16)(v == set[k + 1]) | (krait_v16)(v == set[k + 2]) | (krait_v16)(v == set[k + 3]);
        uint64_t half[2];
        memcpy(half, &hit, 16);
        /* One bit stays of each byte, and the product has the sum of the bytes at its top. */
        for (int h = 0; h < 2; h++)
            bits |= ((half[h] & UINT64_C(0x8040201008040201)) * UINT64_C(0x0101010101010101) >> 56) << (16 * part + 8 * h);
    }
    return bits;
}

/* The same for those from `i` on that are before `to`. */
static inline uint64_t krait_hits_before(const char* s, int64_t i, int64_t to, const krait_v16* set, int64_t n) {
    if (to - i >= 64) return krait_hits(s + i, set, n);
    char last[64] = { 0 };
    memcpy(last, s + i, (size_t)(to - i));
    return krait_hits(last, set, n) & ((UINT64_C(1) << (to - i)) - 1);
}

/* Where the bytes of `s` from `from` to `to` are that are in `bytes`, and how many. */
static int64_t* krait_positions(krait_str s, krait_str bytes, int64_t from, int64_t to, int64_t* count) {
    krait_v16 set[256];
    bool known[256] = { false };
    int64_t n = 0, all = 0, at = 0;
    for (int64_t i = 0; i < bytes.len; i++) {
        uint8_t b = (uint8_t)bytes.ptr[i];
        if (!known[b]) set[n++] = (krait_v16){ 0 } + b;
        known[b] = true;
    }
    for (; n % 4; n++) set[n] = set[0];
    if (from < 0) from = 0;
    if (to > s.len) to = s.len;
    /* They are counted before there is a place for them. Of a short text, what was seen stays. */
    uint64_t seen[256];
    bool stays = to - from <= (int64_t)(64 * (sizeof seen / sizeof *seen));
    for (int64_t i = from; n && i < to; i += 64) {
        uint64_t bits = krait_hits_before(s.ptr, i, to, set, n);
        all += __builtin_popcountll(bits);
        if (stays) seen[(i - from) / 64] = bits;
    }
    *count = all;
    if (all == 0) return NULL;
    int64_t* out = (int64_t*)krait_hdr_alloc(all * (int64_t)sizeof *out);
    for (int64_t i = from; at < all; i += 64) {
        uint64_t bits = stays ? seen[(i - from) / 64] : krait_hits_before(s.ptr, i, to, set, n);
        int64_t end = at + __builtin_popcountll(bits);
        /* Eight at a time, where there is room for more than there are: nobody can foresee
           how many the next block has. */
        bool room = all - at >= 64;
        for (int64_t k = at; k < end; k += room ? 8 : 1)
            for (int j = 0; j < (room ? 8 : 1); j++) {
                out[k + j] = i + __builtin_ctzll(bits | UINT64_C(1) << 63);
                bits &= bits - 1;
            }
        at = end;
    }
    return out;
}
