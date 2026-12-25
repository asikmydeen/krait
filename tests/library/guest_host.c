#include <pthread.h>
#include <stdio.h>
#include "guest.h"

static void *many(void *p) { guest_add_many(500); return p; }

int main(void) {
    printf("%lld\n", (long long)guest_twice(21));
    const char *why = guest_fails("no") ? "?" : guest_error();
    printf("%s\n", why ? why : "no error");
    guest_item(7);
    printf("%s\n", guest_error());
    pthread_t t[4];
    for (int i = 0; i < 4; i++) pthread_create(&t[i], NULL, many, NULL);
    for (int i = 0; i < 4; i++) pthread_join(t[i], NULL);
    printf("%lld %s\n", (long long)guest_add_many(1), guest_error() ? "error" : "fine");
    char *text = guest_shown(0.25);
    printf("%s\n", text);
    guest_free(text);
    return 0;
}
