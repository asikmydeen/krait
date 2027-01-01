/* Files that the user drags over a window and drops there, for every system. The system says where they are with EV_CARRY, whose `key` is
   1, or 0 when they are gone, and with EV_DROP which they are. The program says with `kw_takes` whether something at that place wants
   them, and what the system is told then is what it said last. `text` is a line for each path, as `std/ui/drop.snru` reads them. */

/* What the program wants of the files over `kw_on` is new. A system that asks by itself, again and again, has nothing to do. */
static void sys_takes(void);
void kw_takes(bool on) {
    pthread_mutex_lock(&kw_lock);
    bool is_new = kw_on->takes != on;
    kw_on->takes = on;
    pthread_mutex_unlock(&kw_lock);
    if (is_new) sys_takes();
}
static bool kw_wants(int64_t window) {
    pthread_mutex_lock(&kw_lock);
    kw_win* w = kw_win_of(window);
    bool takes = w && w->takes;
    pthread_mutex_unlock(&kw_lock);
    return takes;
}
static void kw_carry(int64_t window, double x, double y, bool is_over) { kw_push((kw_event){ .kind = EV_CARRY, .window = window, .x = x, .y = y, .key = is_over }); }
/* Takes the text, which is from malloc. */
static void kw_drop(int64_t window, double x, double y, char* text) { kw_push((kw_event){ .kind = EV_DROP, .window = window, .x = x, .y = y, .text = text }); }

typedef struct { char* text; size_t n, room; } kw_paths;
static void kw_path_byte(kw_paths* to, char c) {
    to->text = kw_grown(to->text, to->n + 1, &to->room, 1);
    to->text[to->n++] = c;
    to->text[to->n] = 0;
}
/* As it is in the file system, or as a part of an address, which has its numbers already. */
static void kw_add_path(kw_paths* to, const char* path, size_t n, bool is_address) {
    if (!n) return;
    if (to->n) kw_path_byte(to, '\n');
    for (size_t i = 0; i < n; i++) {
        bool is_special = !is_address && (path[i] == '%' || path[i] == '\n');
        if (!is_special) { kw_path_byte(to, path[i]); continue; }
        for (const char* p = path[i] == '%' ? "%25" : "%0A"; *p; p++) kw_path_byte(to, *p);
    }
}
