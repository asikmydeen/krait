#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include "memory.h"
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

    /* Threads that outlive their call, whether it failed or not. */
    int64_t before = 0;
    for (int zero = 0; zero < 2; zero++) {
        for (int k = 0; k < 600; k++) {
            if (k == 100) usleep(50000), before = in_use();
            crew_leaves(k % 3, zero);
            if ((crew_error() == NULL) != zero) printf("wrong result\n");
            if (k % 20 == 0) usleep(5000);
        }
        usleep(50000);
        int64_t more = in_use() - before;
        printf("%s: %s\n", zero ? "worked" : "failed", more < 500 * 1000 ? "nothing kept" : "KEEPS MEMORY");
    }
}
