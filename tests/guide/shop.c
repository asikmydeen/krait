/* The library that docs/guide/ffi.md calls. tests/guide_check.py links it. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct { char name[32]; } shop;
typedef struct { double price; int32_t count; } item;

int shop_open(const char *name, shop **out) {
    if (!*name || !(*out = calloc(1, sizeof(shop)))) return 1;
    snprintf((*out)->name, sizeof (*out)->name, "%s", name);
    return 0;
}

int shop_find(shop *s, const char *what, item *out) {
    (void)s;
    *out = (item){2.5, (int32_t)strlen(what)};
    return 0;
}

int shop_total(shop *s, int64_t *sum) {
    (void)s;
    *sum = 12345678901;
    return 0;
}

int shop_names(shop *s, char *text, int64_t size) {
    return snprintf(text, (size_t)size, "%s: tea, milk", s->name);
}

const char *shop_error(void) { return "no name"; }

void shop_close(shop *s) { free(s); }
