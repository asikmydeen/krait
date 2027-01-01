#include "saanru_compute.hpp"
#include <cassert>

int main() {
    std::vector<uint32_t> in{0, 0x12345678, UINT32_MAX, 0x100}, out(3);
    auto fails = [&] {
        try { saanru::map_into(in, out); }
        catch (const std::runtime_error&) { return true; }
        return false;
    };
    assert(fails());
    out.resize(5, 42);
    saanru::map_into(in, out);
    assert((out == std::vector<uint32_t>{0, 7396, 65025, 1, 42}));
    in.push_back(0);
    assert(fails());
    saanru_compute_shutdown();
}
