/* The texts of floats do not depend on the locale of the host. */
#include <locale.h>
#include <stdio.h>
#include <string.h>
#include "decimal.h"

static int same(char* got, const char* want) {
    int ok = got && strcmp(got, want) == 0;
    if (!ok) printf("want %s, got %s\n", want, got ? got : "nothing");
    decimal_free(got);
    return ok;
}

int main(void) {
    /* The last one has a decimal point of two bytes. */
    const char* names[] = {"C", "de_DE.UTF-8", "fr_FR.UTF-8", "fa_IR.UTF-8"};
    for (int i = 0; i < 4; i++) {
        if (!setlocale(LC_ALL, names[i])) continue;
        int ok = same(decimal_fixed(-1234.567, 2), "-1234.57") & same(decimal_fixed(2.5, 0), "2") & same(decimal_fixed(0.5, 12), "0.500000000000")
            & same(decimal_shortest(0.1), "0.1") & same(decimal_shortest(1.5e-7), "1.5e-7") & same(decimal_shortest(0x1p-44), "5.684341886080802e-14");
        ok &= decimal_parsed("2.5e-1") == 0.25 && decimal_parsed("-1234.567") == -1234.567;
        if (!ok) printf("wrong with %s\n", names[i]);
    }
    printf("%s\n", decimal_parsed("1,5") == 0 && decimal_error() ? "done" : "took 1,5 for a number");
}
