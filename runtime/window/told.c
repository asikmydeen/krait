/* What the system and a program say to each other outside of its windows, for every system: files and links that the user opens with it
   and a second start come as EV_OPEN and EV_REOPEN. Notifications, the number on the icon and the icon beside the clock are in
   system.m and session.c. In a test nothing of that is shown, and what the program asks for is printed. */

/* Who the program is, and what it wants to hear: said before its window opens, and then the same. */
static struct { char* id; bool is_bundled, opens, reopens; char* given; } kw_self;
void kw_known_as(const char* id, int64_t n, bool is_bundled, bool opens, bool reopens, const char* given, int64_t m) {
    free(kw_self.id);
    free(kw_self.given);
    kw_self.id = strndup(id, (size_t)n);
    kw_self.given = strndup(given, (size_t)m);
    if (!kw_self.id || !kw_self.given) abort();
    kw_self.is_bundled = is_bundled;
    kw_self.opens = opens;
    kw_self.reopens = reopens;
}
/* From any thread. Takes the text, which is from malloc: a line for each path or link, as `kw_add_path` makes it. */
static void kw_opened_with(char* text) { if (text) kw_push((kw_event){ .kind = EV_OPEN, .text = text }); }
static void kw_reopened(void) { kw_push((kw_event){ .kind = EV_REOPEN }); }

/* `open /a|/b` as if the user had opened these two, `reopen`, `tray` for what is beside the clock, `tray Quit` to choose that in its
   menu, and `press tray`. */
static void sys_play_tray(const char* item, bool is_press);
static bool kw_play_app(const char* step) {
    if (!strncmp(step, "open ", 5)) {
        kw_paths all = { 0 };
        for (const char* p = step + 5; *p;) {
            size_t n = strcspn(p, "|");
            kw_add_path(&all, p, n, false);
            p += n + (p[n] == '|');
        }
        kw_opened_with(all.text);
    } else if (!strcmp(step, "reopen")) kw_reopened();
    else if (!strcmp(step, "tray")) sys_play_tray("", false);
    else if (!strncmp(step, "tray ", 5)) sys_play_tray(step + 5, false);
    else if (!strcmp(step, "press tray")) sys_play_tray("", true);
    else return false;
    return true;
}
