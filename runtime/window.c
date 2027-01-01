/* What a program calls of `window.m`, which is compiled apart from it. */
extern int kw_main(int (*run)(void), size_t stack);
extern void kw_open(const char* title, int64_t n, int64_t w, int64_t h), kw_show(void), kw_begin(void);
extern bool kw_end(int64_t background, bool last_attempt), kw_dark(void), kw_calm(void);
extern bool kw_await(void (*call)(void));
extern void kw_call(void);
extern void kw_window(int64_t number), kw_window_open(int64_t number, const char* title, int64_t n, int64_t w, int64_t h, bool can_resize, bool can_close), kw_window_close(int64_t number), kw_window_title(const char* title, int64_t n);
extern int64_t kw_event_window(void);
extern bool kw_is_free(void);
extern void kw_cancel_quit(void);
static void krait_win_cancel_quit(void) { kw_cancel_quit(); }
extern int64_t kw_next(void), kw_event_x(void), kw_event_y(void), kw_event_key(void), kw_event_mods(void), kw_event_clicks(void), kw_width(void), kw_height(void);
extern const char *kw_event_text(void), *kw_paste(void);
extern void kw_radius(int64_t a, int64_t b, int64_t c, int64_t d), kw_border(int64_t i, int64_t width, int64_t color), kw_stop(int64_t color, double part, int64_t px, int64_t how);
extern void kw_fill(int64_t x, int64_t y, int64_t w, int64_t h, int64_t color, double angle);
extern void kw_shadow(int64_t x, int64_t y, int64_t w, int64_t h, int64_t dx, int64_t dy, int64_t blur, int64_t spread, int64_t color, bool is_inside);
extern void kw_ring(int64_t x, int64_t y, int64_t w, int64_t h, int64_t width, int64_t offset, int64_t color);
extern void kw_clip_to(int64_t x, int64_t y, int64_t w, int64_t h), kw_unclip(void), kw_fade(double by);
extern void kw_with_font(int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing, int64_t white_space);
extern int64_t kw_measure(const char* p, int64_t n, int64_t room), kw_narrow(void), kw_wide(void), kw_above(void), kw_below(void);
extern int64_t kw_caret_at(const char* p, int64_t n, int64_t byte), kw_byte_at(const char* p, int64_t n, int64_t x), kw_step(const char* p, int64_t n, int64_t byte, int64_t by, bool is_word);
extern int64_t kw_visual_step(const char* p, int64_t n, int64_t byte, int64_t by, int64_t room), kw_beside(const char* p, int64_t n, int64_t from, int64_t to, bool is_last, int64_t room);
extern bool kw_goes_back(const char* p, int64_t n);
static int64_t krait_win_visual_step(krait_str t, int64_t byte, int64_t by, int64_t room) { return kw_visual_step(t.ptr, t.len, byte, by, room); }
static int64_t krait_win_beside(krait_str t, int64_t from, int64_t to, bool is_last, int64_t room) { return kw_beside(t.ptr, t.len, from, to, is_last, room); }
static bool krait_win_goes_back(krait_str t) { return kw_goes_back(t.ptr, t.len); }
extern void kw_text(const char* p, int64_t n, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t under, int64_t most, bool has_ellipsis);
extern void kw_caret_is(int64_t x, int64_t y, int64_t w, int64_t h), kw_cursor(int64_t c), kw_copy(const char* p, int64_t n);
extern bool kw_is_read(void), kw_leans(void);
extern void kw_filter_by(int64_t kind, double amount, int64_t x, int64_t y, int64_t color), kw_matrix(int64_t i, double x), kw_blend_as(int64_t mode), kw_layer_begin(double opacity, double scale), kw_layer_end(void), kw_space(int64_t what), kw_glass(int64_t x, int64_t y, int64_t w, int64_t h, int64_t bend);
extern int64_t kw_now_is(void);
extern void kw_hit(int64_t visits);
static void krait_win_hit(int64_t visits) { kw_hit(visits); }
extern void kw_drag(void), kw_options(int64_t least_w, int64_t least_h, int64_t glass, bool has_bar), kw_ask(int64_t number, int64_t kind, const char* const parts[4], const int64_t lengths[4]);
extern void kw_tick(bool on), kw_stop_light(int64_t l, int64_t a, int64_t b), kw_gradient(int64_t how, int64_t x, int64_t y, int64_t wide, int64_t high);
extern void kw_blink(bool on), kw_can(int64_t what);
extern int64_t kw_place_in(const char* p, int64_t n, int64_t byte, int64_t room, bool leans), kw_place_line(void), kw_byte_in(const char* p, int64_t n, int64_t line, int64_t x, int64_t room);
extern void kw_select(const char* p, int64_t n, int64_t from, int64_t to, bool goes_on, bool is_mark, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color);
extern void kw_item_is(int64_t node, int64_t id, int64_t around, int64_t kind, int64_t state), kw_item_place(int64_t x, int64_t y, int64_t w, int64_t h);
extern void kw_item_text(int which, const char* p, int64_t n), kw_items_end(int64_t anchor, int64_t caret);
extern void kw_item_row(int64_t row, int64_t rows), kw_item_marks(int64_t anchor, int64_t caret), kw_where(bool is_known, int64_t a, int64_t b, int64_t c, int64_t d), kw_note(bool on);
extern int64_t kw_noted(int64_t i);
extern void kw_icons(const char* p, int64_t n), kw_icon(int64_t icon, int64_t x, int64_t y, int64_t w, int64_t h, int64_t color);
extern int64_t kw_picture_size(const char* p, int64_t n, int64_t id);
extern void kw_picture(const char* p, int64_t n, int64_t id, int64_t x, int64_t y, int64_t w, int64_t h, int64_t left, int64_t top, int64_t wide, int64_t high);
extern void kw_mask_number(double x), kw_mask(int64_t kind, bool is_odd, int64_t x, int64_t y, bool is_layer);
extern void kw_tile(int64_t x, int64_t y, int64_t w, int64_t h, int64_t by_x, int64_t by_y), kw_tiles(const char* p, int64_t n, int64_t id, int64_t x, int64_t y, int64_t w, int64_t h);

static int64_t krait_win_measures(krait_str t, int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing, int64_t white_space, int64_t room, int64_t out[4]) {
    kw_with_font(size, weight, italic, family, spacing, white_space);
    int64_t lines = kw_measure(t.ptr, t.len, room);
    out[0] = kw_narrow();
    out[1] = kw_wide();
    out[2] = kw_above();
    out[3] = kw_below();
    return lines;
}
static void krait_win_open(krait_str title, int64_t w, int64_t h) {
#ifdef KRAIT_UI_ALLOCATIONS
    extern void kw_count_allocations(void (*read_counts)(uint64_t*, uint64_t*));
    kw_count_allocations(krait_ui_counted);
#endif
    kw_open(title.ptr, title.len, w, h);
    krait_ui_measures = krait_win_measures;
}
/* Everything else is about the window that was chosen last, by its number. The main one has 0. */
static void krait_win_window(int64_t number) { kw_window(number); }
static void krait_win_window_open(int64_t number, krait_str title, int64_t w, int64_t h, bool can_resize, bool can_close) { kw_window_open(number, title.ptr, title.len, w, h, can_resize, can_close); }
static void krait_win_window_close(int64_t number) { kw_window_close(number); }
static void krait_win_window_title(krait_str title) { kw_window_title(title.ptr, title.len); }
static int64_t krait_win_event_window(void) { return kw_event_window(); }
static bool krait_win_is_free(void) { return kw_is_free(); }
/* What is in the fonts of the program, before the window opens. */
extern void kw_fonts_are(const char* table, int64_t n, const char* (*file)(int64_t i, int64_t* size));
/* A file that is in the program, by the number that `src/ui/files.rs` gave it. */
#ifdef KRAIT_WINDOW_FILES
extern const char* kw_file(int64_t i, int64_t* n);
static void krait_win_fonts(krait_str table) { kw_fonts_are(table.ptr, table.len, kw_file); }
static krait_string krait_win_file(int64_t i) { int64_t n; const char* s = kw_file(i, &n); return krait_string_from(s, n); }
#else
static void krait_win_fonts(krait_str table) {}
static krait_string krait_win_file(int64_t i) { return krait_string_from("", 0); }
#endif
static void krait_win_mask_number(double x) { kw_mask_number(x); }
static void krait_win_mask(int64_t kind, bool is_odd, int64_t x, int64_t y, bool is_layer) { kw_mask(kind, is_odd, x, y, is_layer); }
static void krait_win_tile(int64_t x, int64_t y, int64_t w, int64_t h, int64_t by_x, int64_t by_y) { kw_tile(x, y, w, h, by_x, by_y); }
/* The picture in that file. Those that a program made have numbers above 0. */
static void krait_win_tiles(int64_t file, int64_t x, int64_t y, int64_t w, int64_t h) {
#ifdef KRAIT_WINDOW_FILES
    int64_t n;
    const char* s = kw_file(file, &n);
    kw_tiles(s, n, -1 - file, x, y, w, h);
#endif
}
static krait_string krait_win_text_of(const char* s) { return krait_string_from(s, (int64_t)strlen(s)); }
static krait_string krait_win_event_text(void) { return krait_win_text_of(kw_event_text()); }
static krait_string krait_win_paste(void) { return krait_win_text_of(kw_paste()); }
static void krait_win_show(void) { kw_show(); }
static void krait_win_begin(void) { kw_begin(); }
static bool krait_win_end(int64_t background, bool last_attempt) { return kw_end(background, last_attempt); }
static bool krait_win_dark(void) { return kw_dark(); }
static bool krait_win_calm(void) { return kw_calm(); }
extern bool kw_was_hidden(void);
static bool krait_win_was_hidden(void) { return kw_was_hidden(); }
static int64_t krait_win_next(void) { return kw_next(); }
/* Waits for the next event, or a `krait_win_call`, while other tasks go on. */
static krait_loop* krait_win_loop;
static krait_task* krait_win_task;
static void krait_win_awake(void) { krait_task_call(krait_win_loop, krait_win_task); }
static void krait_win_wait(void) {
    fflush(stdout);
    krait_loop* l = krait_win_loop = krait_loop_get();
    krait_win_task = l->now;
    krait_poll_open(l);
    if (kw_await(krait_win_awake)) krait_task_answer(l);
}
static void krait_win_call(void) { kw_call(); }
/* Between two frames, also when there is always something new to draw. */
static void krait_win_pause(void) {
    krait_loop* l = krait_loop_get();
    if (l->poll >= 0 || l->timer_count) krait_poll(l, false);
    if (l->ready.first) krait_task_pause();
}
static int64_t krait_win_event_x(void) { return kw_event_x(); }
static int64_t krait_win_event_y(void) { return kw_event_y(); }
static int64_t krait_win_event_key(void) { return kw_event_key(); }
static int64_t krait_win_event_mods(void) { return kw_event_mods(); }
static int64_t krait_win_event_clicks(void) { return kw_event_clicks(); }
static int64_t krait_win_width(void) { return kw_width(); }
static int64_t krait_win_height(void) { return kw_height(); }
static void krait_win_radius(int64_t a, int64_t b, int64_t c, int64_t d) { kw_radius(a, b, c, d); }
static void krait_win_border(int64_t i, int64_t width, int64_t color) { kw_border(i, width, color); }
static void krait_win_stop(int64_t color, double part, int64_t px, int64_t how) { kw_stop(color, part, px, how); }
static void krait_win_fill(int64_t x, int64_t y, int64_t w, int64_t h, int64_t color, double angle) { kw_fill(x, y, w, h, color, angle); }
static void krait_win_shadow(int64_t x, int64_t y, int64_t w, int64_t h, int64_t dx, int64_t dy, int64_t blur, int64_t spread, int64_t color, bool is_inside) { kw_shadow(x, y, w, h, dx, dy, blur, spread, color, is_inside); }
static void krait_win_ring(int64_t x, int64_t y, int64_t w, int64_t h, int64_t width, int64_t offset, int64_t color) { kw_ring(x, y, w, h, width, offset, color); }
static void krait_win_clip(int64_t x, int64_t y, int64_t w, int64_t h) { kw_clip_to(x, y, w, h); }
static void krait_win_unclip(void) { kw_unclip(); }
static void krait_win_fade(double by) { kw_fade(by); }
static void krait_win_font(int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing, int64_t white_space) { kw_with_font(size, weight, italic, family, spacing, white_space); }
static int64_t krait_win_caret_at(krait_str t, int64_t byte) { return kw_caret_at(t.ptr, t.len, byte); }
static int64_t krait_win_byte_at(krait_str t, int64_t x) { return kw_byte_at(t.ptr, t.len, x); }
static int64_t krait_win_step(krait_str t, int64_t byte, int64_t by, bool is_word) { return kw_step(t.ptr, t.len, byte, by, is_word); }
static void krait_win_text(krait_str t, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t under, int64_t most, bool has_ellipsis) { kw_text(t.ptr, t.len, x, y, w, line_height, color, align, under, most, has_ellipsis); }
static void krait_win_caret_is(int64_t x, int64_t y, int64_t w, int64_t h) { kw_caret_is(x, y, w, h); }
static void krait_win_cursor(int64_t c) { kw_cursor(c); }
static void krait_win_copy(krait_str t) { kw_copy(t.ptr, t.len); }
static void krait_win_filter(int64_t kind, double amount, int64_t x, int64_t y, int64_t color) { kw_filter_by(kind, amount, x, y, color); }
static void krait_win_matrix(int64_t i, double x) { kw_matrix(i, x); }
static void krait_win_blend(int64_t mode) { kw_blend_as(mode); }
static void krait_win_layer(double opacity, double scale) { kw_layer_begin(opacity, scale); }
static void krait_win_space(int64_t what) { kw_space(what); }
static void krait_win_layer_end(void) { kw_layer_end(); }
static void krait_win_glass(int64_t x, int64_t y, int64_t w, int64_t h, int64_t bend) { kw_glass(x, y, w, h, bend); }
static void krait_win_drag(void) { kw_drag(); }
static void krait_win_options(int64_t least_w, int64_t least_h, int64_t glass, bool has_bar) { kw_options(least_w, least_h, glass, has_bar); }
static void krait_win_ask(int64_t number, int64_t kind, krait_str title, krait_str text, krait_str yes, krait_str no) {
    const char* parts[4] = { title.ptr, text.ptr, yes.ptr, no.ptr };
    int64_t lengths[4] = { title.len, text.len, yes.len, no.len };
    kw_ask(number, kind, parts, lengths);
}
extern void kw_entry(int64_t node, int64_t id, int64_t around, int64_t kind, int64_t state, int64_t key, int64_t held, const char* p, int64_t n), kw_bar(void);
extern void kw_pop(int64_t checked, int64_t x, int64_t y, int64_t w, int64_t size, bool is_select), kw_line_to(int64_t x0, int64_t y0, int64_t x1, int64_t y1, int64_t width, int64_t color);
static void krait_win_entry(int64_t node, int64_t id, int64_t around, int64_t kind, int64_t state, int64_t key, int64_t held, krait_str title) { kw_entry(node, id, around, kind, state, key, held, title.ptr, title.len); }
static void krait_win_bar(void) { kw_bar(); }
static void krait_win_pop(int64_t checked, int64_t x, int64_t y, int64_t w, int64_t size, bool is_select) { kw_pop(checked, x, y, w, size, is_select); }
static void krait_win_line(int64_t x0, int64_t y0, int64_t x1, int64_t y1, int64_t width, int64_t color) { kw_line_to(x0, y0, x1, y1, width, color); }
extern void kw_entry_icon(int64_t icon), kw_primary(const char* p, int64_t n);
extern int64_t kw_kind(void), kw_byte_under(const char* p, int64_t n, int64_t line, int64_t x, int64_t w, int64_t align, int64_t most, bool has_ellipsis);
extern bool kw_is_over(void);
extern const char* kw_primary_text(void);
extern void kw_select_text(const char* p, int64_t n, int64_t from, int64_t to, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t most, bool has_ellipsis);
static void krait_win_entry_icon(int64_t icon) { kw_entry_icon(icon); }
/* A test can have the keys of another system. */
static int64_t krait_win_kind(void) {
    const char* keys = getenv("KRAIT_UI_PLAY") ? getenv("KRAIT_UI_KEYS") : NULL;
    return keys ? !strcmp(keys, "linux") : kw_kind();
}
static int64_t krait_win_byte_under(krait_str t, int64_t line, int64_t x, int64_t w, int64_t align, int64_t most, bool has_ellipsis) { return kw_byte_under(t.ptr, t.len, line, x, w, align, most, has_ellipsis); }
static bool krait_win_is_over(void) { return kw_is_over(); }
static void krait_win_select_text(krait_str t, int64_t from, int64_t to, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t most, bool has_ellipsis) { kw_select_text(t.ptr, t.len, from, to, x, y, w, line_height, color, align, most, has_ellipsis); }
static void krait_win_primary(krait_str t) { kw_primary(t.ptr, t.len); }
static krait_string krait_win_primary_text(void) { return krait_win_text_of(kw_primary_text()); }
static int64_t krait_win_now(void) { return kw_now_is(); }
static void krait_win_tick(bool on) { kw_tick(on); }
static void krait_win_stop_light(int64_t l, int64_t a, int64_t b) { kw_stop_light(l, a, b); }
static void krait_win_gradient(int64_t how, int64_t x, int64_t y, int64_t wide, int64_t high) { kw_gradient(how, x, y, wide, high); }
static void krait_win_blink(bool on) { kw_blink(on); }
static void krait_win_can(int64_t what) { kw_can(what); }
static int64_t krait_win_place_in(krait_str t, int64_t byte, int64_t room, bool leans) { return kw_place_in(t.ptr, t.len, byte, room, leans); }
static int64_t krait_win_place_line(void) { return kw_place_line(); }
static int64_t krait_win_byte_in(krait_str t, int64_t line, int64_t x, int64_t room) { return kw_byte_in(t.ptr, t.len, line, x, room); }
static bool krait_win_leans(void) { return kw_leans(); }
static void krait_win_select(krait_str t, int64_t from, int64_t to, bool goes_on, bool is_mark, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color) { kw_select(t.ptr, t.len, from, to, goes_on, is_mark, x, y, w, line_height, color); }
static bool krait_win_is_read(void) { return kw_is_read(); }
static void krait_win_item(int64_t node, int64_t id, int64_t around, int64_t kind, int64_t state) { kw_item_is(node, id, around, kind, state); }
static void krait_win_item_place(int64_t x, int64_t y, int64_t w, int64_t h) { kw_item_place(x, y, w, h); }
static void krait_win_item_texts(krait_str name, krait_str value, krait_str placeholder) {
    kw_item_text(0, name.ptr, name.len);
    kw_item_text(1, value.ptr, value.len);
    kw_item_text(2, placeholder.ptr, placeholder.len);
}
static void krait_win_item_row(int64_t row, int64_t rows) { kw_item_row(row, rows); }
extern void kw_item_range(double now, double least, double most, double step, bool is_upright), kw_finger(int64_t what);
static void krait_win_item_tip(krait_str text) { kw_item_text(3, text.ptr, text.len); }
static void krait_win_item_range(double now, double least, double most, double step, bool is_upright) { kw_item_range(now, least, most, step, is_upright); }
static void krait_win_finger(int64_t what) { kw_finger(what); }
static void krait_win_item_marks(int64_t anchor, int64_t caret) { kw_item_marks(anchor, caret); }
static void krait_win_items_end(int64_t anchor, int64_t caret) { kw_items_end(anchor, caret); }
static void krait_win_where(bool is_known, int64_t a, int64_t b, int64_t c, int64_t d) { kw_where(is_known, a, b, c, d); }
static void krait_win_note(bool on) { kw_note(on); }
static int64_t krait_win_noted(int64_t i) { return kw_noted(i); }
extern void kw_canvas_text(int64_t i, const char* p, int64_t n), kw_canvas(const double* calls, int64_t count, int64_t x, int64_t y, int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing);
static void krait_win_canvas_text(int64_t i, krait_str t) { kw_canvas_text(i, t.ptr, t.len); }
static void krait_win_canvas(void* calls, int64_t count, int64_t x, int64_t y, int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing) { kw_canvas(calls, count, x, y, size, weight, italic, family, spacing); }
static void krait_win_icons(krait_str shapes) { kw_icons(shapes.ptr, shapes.len); }
static void krait_win_icon(int64_t icon, int64_t x, int64_t y, int64_t w, int64_t h, int64_t color) { kw_icon(icon, x, y, w, h, color); }
static int64_t krait_win_picture_size(krait_str source, int64_t id) { return kw_picture_size(source.ptr, source.len, id); }
static void krait_win_picture(krait_str source, int64_t id, int64_t x, int64_t y, int64_t w, int64_t h, int64_t left, int64_t top, int64_t wide, int64_t high) { kw_picture(source.ptr, source.len, id, x, y, w, h, left, top, wide, high); }
/* A picture as the bytes of a file, made from those of another one. `krait_win_remade_why` says at once why there is none. */
extern char* kw_remade(const char* p, int64_t n, int64_t w, int64_t h, int64_t quality, int64_t* count, const char** why);
static KRAIT_PER_THREAD const char* krait_win_remade_no;
static krait_string krait_win_remade(krait_str p, int64_t w, int64_t h, int64_t quality) {
    int64_t n;
    char* made = kw_remade(p.ptr, p.len, w, h, quality, &n, &krait_win_remade_no);
    krait_string s = krait_string_from(made ? made : "", n);
    free(made);
    return s;
}
static krait_string krait_win_remade_why(void) { return krait_win_text_of(krait_win_remade_no ? krait_win_remade_no : ""); }
extern void kw_takes(bool on);
static void krait_win_takes(bool on) { kw_takes(on); }
extern void kw_known_as(const char* id, int64_t n, bool is_bundled, bool opens, bool reopens, const char* given, int64_t m), kw_to_front(void), kw_quit(void);
extern bool kw_notify(const char* title, int64_t n, const char* text, int64_t m), kw_badge(int64_t n);
extern void kw_tray(int64_t node, int64_t id, const char* name, int64_t n, int64_t icon, bool is_pressed), kw_no_tray(void);
/* An empty text may have no address. */
static krait_str krait_win_some(krait_str s) { if (!s.ptr) s.ptr = ""; return s; }
static void krait_win_known_as(krait_str id, bool is_bundled, bool opens, bool reopens, krait_str given) { kw_known_as(krait_win_some(id).ptr, id.len, is_bundled, opens, reopens, krait_win_some(given).ptr, given.len); }
static bool krait_win_notify(krait_str title, krait_str text) { return kw_notify(krait_win_some(title).ptr, title.len, krait_win_some(text).ptr, text.len); }
static bool krait_win_badge(int64_t n) { return kw_badge(n); }
static void krait_win_to_front(void) { kw_to_front(); }
static void krait_win_quit(void) { kw_quit(); }
static void krait_win_tray(int64_t node, int64_t id, krait_str name, int64_t icon, bool is_pressed) { kw_tray(node, id, krait_win_some(name).ptr, name.len, icon, is_pressed); }
static void krait_win_no_tray(void) { kw_no_tray(); }
