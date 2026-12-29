/* Who measures the texts of `std::ui`: nobody in a test, which has a font of its own, and the
   system once there is a window. */
static int64_t (*krait_ui_measures)(krait_str text, int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing, int64_t white_space, int64_t room, int64_t out[4]);
static int64_t krait_ui_found[4];
/* How many lines there are. `krait_ui_result` has the widest word, the widest line, and how far
   the letters go above and below their line. */
static int64_t krait_ui_measure(krait_str text, int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing, int64_t white_space, int64_t room) {
    return krait_ui_measures ? krait_ui_measures(text, size, weight, italic, family, spacing, white_space, room, krait_ui_found) : 0;
}
static int64_t krait_ui_result(int64_t i) { return krait_ui_found[i & 3]; }
