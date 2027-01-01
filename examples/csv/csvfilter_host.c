/* Filters stdin to stdout from C:  ./csvfilter COLUMN VALUE < people.csv
 *
 *     saanru build csvfilter.snru --lib -o csvfilter
 *     cc -O2 csvfilter_host.c csvfilter.dylib -o csvfilter             (macOS)
 *     cc -O2 csvfilter_host.c "$PWD/libcsvfilter.so" -o csvfilter      (Linux)
 */
#include <stdio.h>
#include <string.h>
#include "csvfilter.h"

enum { MAX_ROW = 1 << 20, SIZE = MAX_ROW + (1 << 18) };
static uint8_t in[SIZE], out[SIZE];

int main(int argc, char** argv) {
    if (argc != 3) return fprintf(stderr, "usage: %s COLUMN VALUE < file.csv\n", argv[0]), 2;
    int64_t state[16];
    int32_t status = csvfilter_start(state, 16, ',', true, -1, MAX_ROW);
    size_t held = 0;
    bool last = false;
    while (!status && !csvfilter_error() && !last) {
        size_t n = fread(in + held, 1, SIZE - held, stdin);
        last = n == 0;
        held += n;
        status = csvfilter_feed(state, 16, in, (int64_t)held, last, (const uint8_t*)argv[1], (int64_t)strlen(argv[1]), 0,
                                (const uint8_t*)argv[2], (int64_t)strlen(argv[2]), out, SIZE);
        fwrite(out, 1, (size_t)state[1], stdout);
        held -= (size_t)state[0];
        memmove(in, in + state[0], held);
    }
    if (csvfilter_error()) return fprintf(stderr, "error: %s\n", csvfilter_error()), 2;
    if (status) return fprintf(stderr, "error: status %d at byte %lld\n", status, (long long)state[4]), 1;
    fprintf(stderr, "kept %lld of %lld rows\n", (long long)state[3], (long long)state[2]);
    return 0;
}
