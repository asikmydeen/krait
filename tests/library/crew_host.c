#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include "crew.h"

static void* work(void* arg) {
    int64_t mine[500], sum = 0, bad = 0;
    for (int i = 0; i < 500; i++) sum += mine[i] = i * *(int*)arg;
    for (int r = 0; r < 200; r++) {
        if (crew_total(mine, 500) != sum || crew_error()) bad++;
        crew_fails(20, 0);
        /* Whatever still ran would write over this. */
        volatile char frame[4096];
        memset((char*)frame, 1, sizeof frame);
        for (int i = 0; i < 4096; i++) bad += frame[i] != 1;
        if (!crew_error()) bad++;
    }
    *(int*)arg = (int)bad;
    return NULL;
}

int main(void) {
    pthread_t t[4];
    int seeds[4] = {1, 2, 3, 4};
    for (int i = 0; i < 4; i++) pthread_create(&t[i], NULL, work, &seeds[i]);
    for (int i = 0; i < 4; i++) pthread_join(t[i], NULL);
    printf("wrong: %d %d %d %d\n", seeds[0], seeds[1], seeds[2], seeds[3]);
    crew_fails(3, 0);
    printf("%s\n", crew_error());
}
