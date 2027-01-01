/* Text to floats, and the shortest text of a float. */

/* w = w * by + add, for a whole number of `len` words, the lowest first. */
static int saanru_big(uint32_t* w, int len, uint32_t by, uint32_t add) {
    uint64_t c = add;
    for (int i = 0; i < len; i++) { c += (uint64_t)w[i] * by; w[i] = (uint32_t)c; c >>= 32; }
    if (c) w[len++] = (uint32_t)c;
    return len;
}
static int saanru_big_power(uint32_t* w, int len, uint32_t base, int k) {
    while (k > 0) {
        uint32_t by = 1;
        for (; k > 0 && by <= UINT32_MAX / base; k--) by *= base;
        len = saanru_big(w, len, by, 0);
    }
    return len;
}

/* The power of two that is the first bit of 10^k. */
static int saanru_ten_log2(int k) { return k * 1741647 >> 19; }

/* 10^k for k from -292 to 324, times the power of two that gives it 128 bits, and rounded up.
   The first half comes first. Each is made when it is needed for the first time. */
static const uint64_t* saanru_ten(int k) {
    static uint64_t made[617][2];
    uint64_t* ten = made[k + 292];
    if (__atomic_load_n(&ten[0], __ATOMIC_ACQUIRE)) return ten;
    /* Twos do not matter, so this is 5^k, or a power of two divided by 5^-k, which has 128 bits. */
    uint32_t w[32] = { 1 };
    int len = 1;
    if (k >= 0) len = saanru_big_power(w, len, 5, k);
    else {
        int bits = 127 - saanru_ten_log2(k) + k;
        len = bits / 32 + 1;
        w[0] = 0;
        w[len - 1] = (uint32_t)1 << bits % 32;
        for (int i = -k; i > 0; i--) {
            uint64_t c = 0;
            for (int j = len; j-- > 0; c %= 5) { c = c << 32 | w[j]; w[j] = (uint32_t)(c / 5); }
        }
        while (!w[len - 1]) len--;
    }
    int from = len * 32 - __builtin_clz(w[len - 1]) - 128;
    uint64_t half[2] = { 0, 0 };
    bool more = k < 0;
    for (int i = 0; i < from + 128; i++) {
        if (!(w[i / 32] >> i % 32 & 1)) continue;
        if (i < from) more = true;
        else half[i - from < 64] |= UINT64_C(1) << (i - from) % 64;
    }
    if (more && ++half[1] == 0) half[0]++;
    ten[1] = half[1];
    __atomic_store_n(&ten[0], half[0], __ATOMIC_RELEASE);
    return ten;
}

/* Whether the digits times 10^e round to the f64 after x and not to x, which is not negative:
   compares them with the middle of the two, m * 2^q. Both sides get the factors that make
   them whole; with 801 digits they have up to 2713 bits. */
static bool saanru_rounds_up(const char* digits, int n, int e, double x) {
    uint32_t w[2][96];
    uint64_t bits;
    memcpy(&bits, &x, sizeof bits);
    int field = (int)(bits >> 52), q = (field ? field : 1) - 1076;
    uint64_t m = ((bits & ((UINT64_C(1) << 52) - 1)) | (uint64_t)(field != 0) << 52) * 2 + 1;
    w[1][0] = (uint32_t)m;
    w[1][1] = (uint32_t)(m >> 32);
    int len[2] = { 0, w[1][1] ? 2 : 1 };
    for (int i = 0; i < n;) {
        uint32_t by = 1, add = 0;
        for (; i < n && by < 1000000000; i++) { by *= 10; add = add * 10 + (uint32_t)(digits[i] - '0'); }
        len[0] = saanru_big(w[0], len[0], by, add);
    }
    len[e < 0] = saanru_big_power(w[e < 0], len[e < 0], 5, e < 0 ? -e : e);
    len[e < q] = saanru_big_power(w[e < q], len[e < q], 2, e < q ? q - e : e - q);
    if (len[0] != len[1]) return len[0] > len[1];
    for (int i = len[0] - 1; i >= 0; i--)
        if (w[0][i] != w[1][i]) return w[0][i] > w[1][i];
    return bits & 1;
}

/* m * 10^e as the closest f64, or -1 where this cannot tell which one that is. m is not 0. */
static double saanru_scaled(uint64_t m, int64_t e) {
    if (e < -292 || e > 308) return -1;
    const uint64_t* ten = saanru_ten((int)e);
    int zeros = __builtin_clzll(m);
    m <<= zeros;
    unsigned __int128 low = (unsigned __int128)ten[1] * m, high = (unsigned __int128)ten[0] * m + (uint64_t)(low >> 64);
    uint64_t top = (uint64_t)(high >> 64), rest = (uint64_t)high;
    /* An f64 has the first 53 of these 63 or 64 bits. What the power has too much makes less
       than 1 in `rest`, which only matters in the middle between two of them. */
    int drop = 10 + (int)(top >> 63), power = drop + 1 + saanru_ten_log2((int)e) - zeros;
    uint64_t c = top >> drop, left = top & ((UINT64_C(1) << drop) - 1), middle = UINT64_C(1) << (drop - 1);
    if (left == middle && rest == 0) return -1;
    c += left >= middle;
    if (c >> 53) { c >>= 1; power++; }
    if (power < -1074 || power > 971) return -1;
    uint64_t bits = (uint64_t)(power + 1075) << 52 | (c & ((UINT64_C(1) << 52) - 1));
    double x;
    memcpy(&x, &bits, sizeof x);
    return x;
}

/* Checks the form, which `strtod` is less strict about, and leaves out the point, which
   depends on the locale. `strtod` gets 19 digits at most: with some longer texts the one of
   macOS 27 ends the process. No f64 needs more than 800. */
static double saanru_parse_float(saanru_str s, const char* fn, int line) {
    int64_t a = 0, b = s.len, e = 0, shift = 0;
    while (a < b && saanru_ws(s.ptr[a])) a++;
    while (b > a && saanru_ws(s.ptr[b - 1])) b--;
    int minus = a < b && s.ptr[a] == '-', ok = 0, point = 0, more = 0, n = 0;
    if (minus || (a < b && s.ptr[a] == '+')) a++;
    char digits[801], text[48];
    uint64_t m = 0; /* the first 19 of them */
    for (; a < b; a++) {
        char c = s.ptr[a];
        if (c == '.' && !point) { point = 1; continue; }
        if (c < '0' || c > '9') break;
        ok = 1;
        if (n == 800) { more |= c != '0'; shift += !point; continue; }
        if (n > 0 || c != '0') {
            if (n < 19) m = m * 10 + (uint64_t)(c - '0');
            digits[n++] = c;
        }
        shift -= point;
    }
    if (n == 0) digits[n++] = '0';
    if (more) { digits[n++] = '1'; shift--; } /* a little more than the digits before */
    if (ok && a < b && (s.ptr[a] == 'e' || s.ptr[a] == 'E')) {
        a++;
        int below = a < b && s.ptr[a] == '-';
        if (below || (a < b && s.ptr[a] == '+')) a++;
        ok = a < b;
        for (; a < b && s.ptr[a] >= '0' && s.ptr[a] <= '9'; a++)
            if (e < INT64_C(100000000000000000)) e = e * 10 + (s.ptr[a] - '0');
        if (below) e = -e;
    }
    if (!ok || a < b) saanru_no_number(s, "a number", fn, line);
    e += shift;
    double x = -1;
    if (n <= 15 && e >= -22 && e <= 22) { /* both numbers are exact, and the result rounds once */
        static const double tens[] = { 1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11,
            1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22 };
        x = e < 0 ? (double)m / tens[-e] : (double)m * tens[e];
    } else if (m > 0 && n <= 19) x = saanru_scaled(m, e);
    if (x < 0) {
        int head = n < 19 ? n : 19;
        memcpy(text, digits, (size_t)head);
        snprintf(text + head, sizeof text - (size_t)head, "e%lld", (long long)(e + n - head));
        x = strtod(text, NULL);
        /* The other digits make it the next f64 at most. Below 10^-324 all is 0. */
        if (n > head && isfinite(x) && e + n > -324 && saanru_rounds_up(digits, n, (int)e, x)) {
            uint64_t bits;
            memcpy(&bits, &x, sizeof bits);
            bits++;
            memcpy(&x, &bits, sizeof x);
        }
    }
    return minus ? -x : x;
}

/* c * ten / 2^128. The last bit is 1 if something is left, which is all that a comparison with
   whole numbers needs. */
static uint64_t saanru_times(const uint64_t* ten, uint64_t c) {
    unsigned __int128 low = (unsigned __int128)ten[1] * c, high = (unsigned __int128)ten[0] * c + (uint64_t)(low >> 64);
    return (uint64_t)(high >> 64) | ((uint64_t)high > 1);
}

/* The fewest digits that read back as `x`, and of those the closest: d * 10^k. This is the
   algorithm Schubfach by Raffaello Giulietti. */
static uint64_t saanru_fewest(double x, int* k) {
    uint64_t bits;
    memcpy(&bits, &x, sizeof bits);
    int field = (int)(bits >> 52 & 2047), q = (field ? field : 1) - 1075;
    uint64_t part = bits & ((UINT64_C(1) << 52) - 1), c = part | (uint64_t)(field != 0) << 52;
    *k = 0;
    if (c == 0) return 0;
    if (q <= 0 && q > -53 && (c & ((UINT64_C(1) << -q) - 1)) == 0) return c >> -q;
    /* x is c * 2^q. What is between its neighbours and closer to x reads back as x. A power of
       two has its lower neighbour at half the distance. All of it times 4 is whole. */
    bool near = part == 0 && field > 1;
    *k = (q * 1262611 - (near ? 524031 : 0)) >> 22;
    const uint64_t* ten = saanru_ten(-*k);
    int h = q + saanru_ten_log2(-*k) + 1;
    uint64_t low = saanru_times(ten, (4 * c - 2 + near) << h) + (c & 1);
    uint64_t at = saanru_times(ten, 4 * c << h);
    uint64_t high = saanru_times(ten, (4 * c + 2) << h) - (c & 1);
    /* With one digit less, or else with the last one rounded down or up. */
    uint64_t s = at / 4, fewer = s / 10;
    if (s >= 10 && (low <= 40 * fewer) != (40 * fewer + 40 <= high)) {
        ++*k;
        return fewer + (40 * fewer + 40 <= high);
    }
    if ((low <= 4 * s) != (4 * s + 4 <= high)) return s + (4 * s + 4 <= high);
    return s + (at > 4 * s + 2 || (at == 4 * s + 2 && (s & 1)));
}

static saanru_string saanru_string_shortest(double x) {
    char text[24], out[48], *end = text + sizeof text;
    if (!isfinite(x)) return saanru_string_from_f64(x, 0);
    int k, at = 0;
    const char* digits = saanru_digits(end, saanru_fewest(x, &k));
    int count = (int)(end - digits), e = k + count - 1;
    while (count > 1 && digits[count - 1] == '0') count--;
    if (signbit(x)) out[at++] = '-';
    int far = e < -4 || e > 15, high = far || e < 0 ? 0 : e, low = (far ? 0 : e) - count + 1;
    for (int place = high; place >= low || place >= 0; place--) {
        int i = (far ? 0 : e) - place;
        if (place == -1) out[at++] = '.';
        out[at++] = i >= 0 && i < count ? digits[i] : '0';
    }
    if (far) {
        out[at++] = 'e';
        const char* p = saanru_signed(end, e);
        memcpy(out + at, p, (size_t)(end - p));
        at += (int)(end - p);
    }
    return saanru_string_from(out, at);
}
