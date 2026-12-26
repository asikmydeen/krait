#include "mandelbrot.h"
#include "sieve.h"
#include <string>

int main(int argc, char** argv) {
    if (argc != 3) return 2;
    const std::string task = argv[1];
    const int count = std::stoi(argv[2]);
    if (task == "sieve") return Sieve().inner_benchmark_loop(count) ? 0 : 1;
    if (task == "mandelbrot") return Mandelbrot().inner_benchmark_loop(count) ? 0 : 1;
    return 2;
}
