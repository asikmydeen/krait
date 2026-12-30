#include <stdint.h>

int64_t callback_pointer_size(void) { return (int64_t)sizeof(void*); }

void *callback_columns(void) {
    static const char *columns[] = {"id", "title", "year"};
    return columns;
}
