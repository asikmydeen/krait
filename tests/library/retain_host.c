#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "memory.h"
#include "retain.h"

static int64_t b[1000], n;
static int wrong;
static void failed(int zero) {
    if (!retain_error() || !zero) wrong++;
}
static void worked(int right) {
    if (retain_error() || !right) wrong++;
}

static void read_ok(void) { worked(retain_read_at(0) == 42); }
static void read_past(void) { failed(retain_read_at(131072) == 0); }
static void nested(void) { failed(retain_nested(1000) == 0); }
static void nested_ok(void) { worked(retain_nested(5) == 17); }
static void parse(void) { failed(retain_parse("no number, but a text that is long enough") == 0); }
static void keep(void) {
    int64_t* r = retain_keep(b, 1000, &n);
    worked(n == 1000 && !memcmp(r, b, sizeof b));
    retain_free(r);
}
static void keep_wrong(void) { n = 9; failed(retain_keep(b, -1, &n) == NULL && n == 0); }
static void change(void) { retain_change(b, 1000, 1000); failed(1); }
static void replace(void) { failed(retain_replace(b, 1000, 999) == NULL); }
static void replace_ok(void) {
    char* s = retain_replace(b, 1000, 1000);
    worked(s && strlen(s) == 52 && b[7] == 5);
    retain_free(s);
}
static void give(void) { n = 9; failed(retain_give(1000, &n) == NULL && n == 0); }
static void no_file(void) { failed(retain_file("/no/such/file") == 0); }

int main(void) {
    struct { const char* name; void (*run)(void); } all[] = {
        {"read_ok", read_ok}, {"read_past", read_past}, {"nested", nested}, {"nested_ok", nested_ok}, {"parse", parse},
        {"keep", keep}, {"keep_wrong", keep_wrong}, {"change", change}, {"replace", replace}, {"replace_ok", replace_ok},
        {"give", give}, {"no_file", no_file},
    };
    for (size_t i = 0; i < sizeof all / sizeof *all; i++) {
        /* What libc keeps for itself comes with the first calls. */
        for (int k = 0; k < 20; k++) all[i].run();
        int64_t before = in_use();
        for (int k = 0; k < 10000; k++) all[i].run();
        int64_t more = in_use() - before;
        /* The smallest leak of one call would be 10000 times 16 bytes; the
           allocator itself may hold on to a few pages. */
        printf("%s: %s\n", all[i].name, more < 160000 ? "nothing kept" : "KEEPS MEMORY");
        if (more >= 160000) printf("  %lld bytes\n", (long long)more);
    }
    printf("wrong: %d\n", wrong);
}
