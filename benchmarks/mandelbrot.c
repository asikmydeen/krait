#include <stdio.h>
#include <stdint.h>

int main(void) {
    int64_t w = 120, h = 120, max_iter = 50, total = 0;
    for (int64_t y = 0; y < h; y++) {
        for (int64_t x = 0; x < w; x++) {
            double cx = (double)x * 3.0 / (double)w - 2.0;
            double cy = (double)y * 2.0 / (double)h - 1.0;
            double zx = 0.0, zy = 0.0;
            int64_t it = 0;
            while (it < max_iter) {
                double nx = zx * zx - zy * zy + cx;
                double ny = 2.0 * zx * zy + cy;
                zx = nx;
                zy = ny;
                if (zx * zx + zy * zy > 4.0) break;
                it++;
            }
            total += it;
        }
    }
    printf("%lld\n", (long long)total);
    return 0;
}
