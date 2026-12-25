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
    long long sum = guest_add_many(1);
    printf("%lld %s\n", sum, guest_error() ? "error" : "fine");
    char *text = guest_shown(0.25);
    printf("%s\n", text);
    guest_free(text);
    /* Python keeps what a call lent to it, also when the call failed, and gives it up later. */
    int wrong = 0;
    for (int i = 0; i < 300; i++) {
        long long divisor = i % 3;
        wrong += guest_lends(divisor) != (divisor ? 100 / divisor : 0) || !guest_error() != !!divisor;
        wrong += guest_first_kept() != 1000;
        wrong += guest_call_kept() != (divisor ? 25 : 0) || !guest_error() != !!divisor;
        wrong += guest_forget() != 2;
    }
    printf("wrong: %d\n", wrong);
    return wrong != 0;
}
