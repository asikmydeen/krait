/* The program of gunzip.snru in C: the same steps and tables, and the checks that a
 * careful C programmer writes. */
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

enum { WINDOW = 32768, PIECE = 1048576, FAST = 10 };

typedef struct { uint8_t* data; int64_t size, at; uint64_t bits; int64_t count; } Input;
typedef struct { uint8_t* data; int64_t at, from, total; uint32_t sum; uint32_t* table; } Output;
typedef struct { uint16_t fast[1 << FAST]; int64_t counts[16]; uint16_t symbols[320]; } Code;

static const char* fail(const char* why) { return why; }

static void fill(Input* in) {
    while (in->count <= 48) {
        if (in->at < in->size) in->bits |= (uint64_t)in->data[in->at] << in->count;
        in->at++;
        in->count += 8;
    }
}

static int64_t take(Input* in, int64_t n) {
    fill(in);
    int64_t value = in->bits & ((UINT64_C(1) << n) - 1);
    in->bits >>= n;
    in->count -= n;
    return value;
}

static void align(Input* in) {
    in->at -= in->count / 8;
    in->bits = 0;
    in->count = 0;
}

static bool past_end(const Input* in) { return in->at - in->count / 8 > in->size; }

static uint32_t* crc_table(void) {
    uint32_t* table = malloc(8 * 256 * sizeof *table);
    for (int i = 0; i < 256; i++) {
        uint32_t c = i;
        for (int bit = 0; bit < 8; bit++) c = c & 1 ? c >> 1 ^ 0xEDB88320 : c >> 1;
        table[i] = c;
    }
    for (int i = 256; i < 8 * 256; i++) table[i] = table[table[i - 256] & 255] ^ table[i - 256] >> 8;
    return table;
}

static uint32_t crc(const uint32_t* table, const uint8_t* b, int64_t from, int64_t to, uint32_t c) {
    int64_t i = from;
    for (; i + 8 <= to; i += 8) {
        uint32_t low = c ^ (b[i] | (uint32_t)b[i + 1] << 8 | (uint32_t)b[i + 2] << 16 | (uint32_t)b[i + 3] << 24);
        c = table[1792 + (low & 255)] ^ table[1536 + (low >> 8 & 255)] ^ table[1280 + (low >> 16 & 255)] ^
            table[1024 + (low >> 24)] ^ table[768 + b[i + 4]] ^ table[512 + b[i + 5]] ^ table[256 + b[i + 6]] ^ table[b[i + 7]];
    }
    for (; i < to; i++) c = table[(c ^ b[i]) & 255] ^ c >> 8;
    return c;
}

static const char* flush(Output* out) {
    out->sum = crc(out->table, out->data, out->from, out->at, out->sum);
    out->total += out->at - out->from;
    while (out->from < out->at) {
        ssize_t n = write(1, out->data + out->from, out->at - out->from);
        if (n <= 0) return fail("cannot write");
        out->from += n;
    }
    if (out->at > WINDOW) {
        memcpy(out->data, out->data + out->at - WINDOW, WINDOW);
        out->at = out->from = WINDOW;
    }
    return NULL;
}

static const char* make_code(Code* c, const uint8_t* lengths, int64_t n) {
    memset(c, 0, sizeof *c);
    for (int64_t i = 0; i < n; i++) c->counts[lengths[i]]++;
    c->counts[0] = 0;
    int64_t left = 1, next[16] = {0}, place[16] = {0};
    for (int size = 1; size < 16; size++) {
        next[size] = (next[size - 1] + c->counts[size - 1]) * 2;
        place[size] = place[size - 1] + c->counts[size - 1];
        left = left * 2 - c->counts[size];
        if (left < 0) return fail("bad code lengths");
    }
    for (int64_t i = 0; i < n; i++) {
        int size = lengths[i];
        if (!size) continue;
        c->symbols[place[size]++] = i;
        if (size <= FAST) {
            int64_t turned = 0;
            for (int bit = 0; bit < size; bit++) turned |= (next[size] >> bit & 1) << (size - 1 - bit);
            for (; turned < 1 << FAST; turned += 1 << size) c->fast[turned] = i * 16 + size;
        }
        next[size]++;
    }
    return NULL;
}

static int64_t long_entry(const Code* c, uint64_t bits) {
    int64_t value = 0, first = 0, index = 0;
    for (int size = 1; size < 16; size++) {
        value = value * 2 + (bits >> (size - 1) & 1);
        int64_t n = c->counts[size];
        if (value - first < n) return c->symbols[index + value - first] * 16 + size;
        index += n;
        first = (first + n) * 2;
    }
    return 0;
}

static const int64_t LENGTH[32] = {3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258};
static const int64_t LENGTH_BITS[32] = {0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0};
static const int64_t DISTANCE[32] = {1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577};
static const int64_t DISTANCE_BITS[32] = {0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13};

static const char* packed_block(Input* in, Output* output, const Code* literals, const Code* distances) {
    uint8_t* out = output->data;
    int64_t at = output->at;
    for (;;) {
        if (at >= WINDOW + PIECE) {
            output->at = at;
            const char* error = flush(output);
            if (error) return error;
            at = output->at;
        }
        fill(in);
        int64_t entry = literals->fast[in->bits & ((1 << FAST) - 1)];
        if (!entry) entry = long_entry(literals, in->bits);
        int64_t symbol = entry >> 4;
        in->bits >>= entry & 15;
        in->count -= entry & 15;
        if (symbol < 256) {
            if (!entry || past_end(in)) return fail("bad or missing data");
            out[at++] = symbol;
        } else if (symbol == 256) {
            output->at = at;
            return NULL;
        } else {
            int64_t kind = symbol - 257, more = LENGTH_BITS[kind];
            int64_t length = LENGTH[kind] + (in->bits & ((1 << more) - 1));
            in->bits >>= more;
            in->count -= more;
            entry = distances->fast[in->bits & ((1 << FAST) - 1)];
            if (!entry) entry = long_entry(distances, in->bits);
            int64_t far = DISTANCE_BITS[entry >> 4];
            in->bits >>= entry & 15;
            int64_t distance = DISTANCE[entry >> 4] + (in->bits & ((1 << far) - 1));
            in->bits >>= far;
            in->count -= (entry & 15) + far;
            if (!entry || !LENGTH[kind] || distance > at || past_end(in)) return fail("bad or missing data");
            for (int64_t i = at; i < at + length; i++) out[i] = out[i - distance];
            at += length;
        }
    }
}

static const char* read_codes(Input* in, Code* literals, Code* distances) {
    static const uint8_t order[19] = {16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15};
    int64_t nl = take(in, 5) + 257, nd = take(in, 5) + 1, n = take(in, 4) + 4;
    uint8_t small[19] = {0}, lengths[320] = {0};
    for (int64_t i = 0; i < n; i++) small[order[i]] = take(in, 3);
    Code sizes;
    const char* error = make_code(&sizes, small, 19);
    if (error) return error;
    for (int64_t i = 0; i < nl + nd;) {
        fill(in);
        int64_t entry = long_entry(&sizes, in->bits);
        if (!entry || past_end(in)) return fail("bad code lengths");
        take(in, entry & 15);
        int64_t symbol = entry >> 4;
        if (symbol < 16) {
            lengths[i++] = symbol;
        } else {
            uint8_t same = symbol == 16 && i > 0 ? lengths[i - 1] : 0;
            int64_t times = symbol == 16 ? 3 + take(in, 2) : symbol == 17 ? 3 + take(in, 3) : 11 + take(in, 7);
            if ((symbol == 16 && !i) || i + times > nl + nd) return fail("bad code lengths");
            memset(lengths + i, same, times);
            i += times;
        }
    }
    error = make_code(literals, lengths, nl);
    return error ? error : make_code(distances, lengths + nl, nd);
}

static const char* fixed_codes(Code* literals, Code* distances) {
    uint8_t lengths[318];
    memset(lengths, 8, 288);
    memset(lengths + 144, 9, 112);
    memset(lengths + 256, 7, 24);
    memset(lengths + 288, 5, 30);
    const char* error = make_code(literals, lengths, 288);
    return error ? error : make_code(distances, lengths + 288, 30);
}

static const char* plain_block(Input* in, Output* out) {
    align(in);
    int64_t left = take(in, 16);
    if (take(in, 16) != 65535 - left) return fail("bad block length");
    align(in);
    if (in->at + left > in->size) return fail("missing data");
    for (; left > 0; left--) {
        if (out->at >= WINDOW + PIECE) {
            const char* error = flush(out);
            if (error) return error;
        }
        out->data[out->at++] = in->data[in->at++];
    }
    return NULL;
}

static const char* inflate(Input* in, Output* out) {
    Code literals, distances;
    for (bool last = false; !last;) {
        last = take(in, 1);
        int64_t kind = take(in, 2);
        if (past_end(in) || kind == 3) return fail("bad or missing block");
        const char* error = NULL;
        if (kind == 0) {
            error = plain_block(in, out);
        } else {
            error = kind == 1 ? fixed_codes(&literals, &distances) : read_codes(in, &literals, &distances);
            if (!error) error = packed_block(in, out, &literals, &distances);
        }
        if (error) return error;
    }
    const char* error = flush(out);
    align(in);
    return error;
}

static void skip_text(Input* in) {
    while (take(in, 8) && !past_end(in)) {}
}

static const char* member(Input* in, Output* out) {
    if (take(in, 16) != 0x8B1F || take(in, 8) != 8) return fail("not a gzip file");
    int64_t flags = take(in, 8);
    take(in, 32);
    take(in, 16);
    if (flags & 4) {
        int64_t n = take(in, 16);
        align(in);
        in->at += n;
    }
    if (flags & 8) skip_text(in);
    if (flags & 16) skip_text(in);
    if (flags & 2) take(in, 16);
    align(in);
    out->sum = 0xFFFFFFFF;
    out->total = out->at = out->from = 0;
    const char* error = inflate(in, out);
    if (error) return error;
    if ((uint32_t)take(in, 32) != ~out->sum || take(in, 32) != (out->total & 0xFFFFFFFF) || past_end(in)) return fail("wrong checksum or length");
    align(in);
    return NULL;
}

int main(int argc, char** argv) {
    if (argc != 2) return fprintf(stderr, "error: usage: gunzip FILE.gz > FILE\n"), 1;
    int fd = open(argv[1], O_RDONLY);
    int64_t size = lseek(fd, 0, SEEK_END), got = 0;
    if (fd < 0 || size < 0) return fprintf(stderr, "error: cannot read %s\n", argv[1]), 1;
    Input in = {malloc(size + 1), size, 0, 0, 0};
    Output out = {malloc(WINDOW + PIECE + 258), 0, 0, 0, 0, crc_table()};
    if (!in.data || !out.data || !out.table) return fprintf(stderr, "error: out of memory\n"), 1;
    lseek(fd, 0, SEEK_SET);
    while (got < size) {
        ssize_t n = read(fd, in.data + got, size - got);
        if (n <= 0) return fprintf(stderr, "error: cannot read %s\n", argv[1]), 1;
        got += n;
    }
    const char* error;
    do error = member(&in, &out);
    while (!error && in.at < size);
    if (error) return fprintf(stderr, "error: %s\n", error), 1;
    return 0;
}
