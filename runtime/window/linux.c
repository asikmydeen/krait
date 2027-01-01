/* A window on Linux for `std::ui`, compiled as one file. What is in each part is in `shared.h`; `desktop.c` and `input.c`
   are what all windows on Linux have in common, and `wayland.c` and `x11.c` what shows them. */
#define _GNU_SOURCE
#include "shared.h"
#include "events.c"
#include "draw.c"
#include "shaders/shaders.h"
#include "vulkan.c"
#include "remake.c"
#include "drop.c"
#include "fonts.c"
#include "told.c"
#include "caret.c"
#include "pango.c"
#include "canvas.c"
#include "desktop.c"
#include "input.c"
#include "atspi.c"
#include "session.c"
#include "wayland.c"
#include "x11.c"
#include "carry.c"

/* Wayland, or else X11. For a test `SAANRU_UI_SYSTEM` says which of them, and one that is played runs without a screen where
   there is none. */
static bool ds_choose_system(void) {
    const char* wish = getenv("SAANRU_UI_SYSTEM");
    bool has_way = (getenv("WAYLAND_DISPLAY") || getenv("WAYLAND_SOCKET")) && !(wish && !strcmp(wish, "x11"));
    bool has_x = getenv("DISPLAY") && !(wish && !strcmp(wish, "wayland"));
    if (ds_is_play && !has_way && !has_x) return true;
    if ((has_way || !has_x) && way_connect()) { ds = &way_system; return true; }
    if (has_x && x_connect()) { ds = &x_system; return true; }
    return ds_is_play;
}
