#pragma once
#include "saanru_compute.h"
#include <stdexcept>
#include <vector>

namespace saanru {
inline void map_into(const std::vector<uint32_t>& input,
                     std::vector<uint32_t>& output) {
    char error[1024] = {};
    if (saanru_compute_map_into(input.data(), input.size(), output.data(), output.size(),
                    error, sizeof error))
        throw std::runtime_error(*error ? error : "compute failed");
}
}
