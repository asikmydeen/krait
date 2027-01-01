// Both Metal hosts use the same timestamp from Core Animation for the first visible drawable.
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#include <stdatomic.h>
#include <stdio.h>

static void gallery_first_present(id<CAMetalDrawable> drawable) {
    static atomic_flag seen = ATOMIC_FLAG_INIT;
    [drawable addPresentedHandler:^(id<MTLDrawable> actual) {
        double presented = actual.presentedTime;
        if (presented > 0 && !atomic_flag_test_and_set(&seen)) {
            fprintf(stderr, "gallery-presented %.9f\n", presented);
        }
    }];
}
