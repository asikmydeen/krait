/* Files that are dragged over a window on Linux: what a source of Wayland or X11 says of them, and what it is told. `drop.c` has what
   comes of it. A source gives a list of addresses, `text/uri-list`. */
static const char ca_files[] = "text/uri-list";

/* The paths in such a list, which is from malloc, or NULL if there are none on this computer. */
static char* ca_paths(const char* list, size_t n) {
    kw_paths all = { 0 };
    char host[256] = "";
    gethostname(host, sizeof host - 1);
    for (size_t at = 0; at < n;) {
        size_t end = at;
        while (end < n && list[end] != '\r' && list[end] != '\n' && list[end]) end++;
        const char* p = list + at;
        size_t left = end - at;
        at = end + 1;
        if (left < 6 || strncasecmp(p, "file:", 5)) continue;
        p += 5;
        left -= 5;
        if (left >= 2 && p[0] == '/' && p[1] == '/') {
            const char* path = memchr(p + 2, '/', left - 2);
            size_t name = path ? (size_t)(path - p) - 2 : 0;
            bool is_here = path && (!name || (name == 9 && !strncasecmp(p + 2, "localhost", 9)) || (name == strlen(host) && !strncasecmp(p + 2, host, name)));
            if (!is_here) continue;
            left -= name + 2;
            p = path;
        }
        if (p[0] == '/') kw_add_path(&all, p, left, true);
    }
    return all.text;
}
static void ca_arrived(int64_t window, double x, double y, const char* list, size_t n) {
    char* paths = ca_paths(list, n);
    if (paths) kw_drop(window, x, y, paths); else kw_carry(window, x, y, false);
}

static void ca_takes(void* of) { (void)of; ds->takes(); }
static void sys_takes(void) { if (ds->takes) ds_do(ca_takes, NULL); }

/* For tests: `carry x y` drags files there, `carry` away again, and `drop x y /a|/b` drops these two. Nobody drops what the window does not
   want at the place where it was last. */
static void ds_play_files(const char* what, double x, double y, const char* paths) {
    if (!strcmp(what, "carry")) { kw_carry(kw_on->number, x, y, *paths); return; }
    if (!kw_wants(kw_on->number)) { printf("drop: nothing takes it\n"); kw_carry(kw_on->number, x, y, false); return; }
    kw_paths all = { 0 };
    for (;;) {
        size_t n = strcspn(paths, "|");
        kw_add_path(&all, paths, n, false);
        if (!paths[n]) break;
        paths += n + 1;
    }
    kw_drop(kw_on->number, x, y, all.text);
}

/* ---- Wayland. An offer is for the surface that the pointer is over, until it leaves or lets go. */
static struct { int64_t window; double x, y; uint32_t serial; bool is_over; } ca_way;
static bool ca_way_wants(void) { return way_dragged && way_dragged->has_files && ca_way.is_over && kw_wants(ca_way.window); }
static void way_takes(void) {
    if (!way_dragged) return;
    bool wants = ca_way_wants();
    SEND(way_dragged->proxy, OFFER_ACCEPT, ca_way.serial, wants ? ca_files : NULL);
    /* The number of a copy: the file stays where it is. */
    if (way.wl_proxy_get_version(way_dragged->proxy) >= 3) SEND(way_dragged->proxy, OFFER_SET_ACTIONS, (uint32_t)wants, (uint32_t)wants);
    way_out();
}
static void way_drag_motion(void* of, void* p, uint32_t time, int32_t x, int32_t y) {
    (void)of; (void)p; (void)time;
    ca_way.x = way_real(x);
    ca_way.y = way_real(y);
    if (way_dragged && way_dragged->has_files) kw_carry(ca_way.window, ca_way.x, ca_way.y, ca_way.is_over);
}
static void way_drag_enter(void* of, void* p, uint32_t serial, void* surface, int32_t x, int32_t y, void* proxy) {
    way_drop_offer(way_dragged);
    way_dragged = proxy ? way_take_offer(proxy) : NULL;
    pthread_mutex_lock(&ds_lock);
    ca_way.is_over = way_what(surface) == ON_WINDOW;
    pthread_mutex_unlock(&ds_lock);
    ca_way.window = kw_on->number;
    ca_way.serial = serial;
    way_drag_motion(of, p, 0, x, y);
    way_takes();
}
static void way_drag_leave(void* of, void* p) {
    (void)of; (void)p;
    if (way_dragged && way_dragged->has_files) kw_carry(ca_way.window, 0, 0, false);
    way_drop_offer(way_dragged);
    way_dragged = NULL;
}
typedef struct { int from; way_offer* offer; int64_t window; double x, y; } ca_dropped;
static void ca_way_done(void* of) {
    way_offer* o = of;
    if (way.wl_proxy_get_version(o->proxy) >= 3) SEND(o->proxy, OFFER_FINISH);
    way_drop_offer(o);
    way_out();
}
/* The source writes the list when it likes, so the main thread does not wait for it. */
static void* ca_way_read(void* of) {
    ca_dropped* d = of;
    size_t n;
    char* list = way_read(d->from, &n);
    ca_arrived(d->window, d->x, d->y, list, n);
    free(list);
    ds_do(ca_way_done, d->offer);
    free(d);
    return NULL;
}
static void way_drag_drop(void* of, void* p) {
    int ends[2];
    ca_dropped* d = ca_way_wants() ? malloc(sizeof *d) : NULL;
    if (!d || pipe2(ends, O_CLOEXEC | O_NONBLOCK)) { free(d); way_drag_leave(of, p); return; }
    *d = (ca_dropped){ ends[0], way_dragged, ca_way.window, ca_way.x, ca_way.y };
    SEND(way_dragged->proxy, OFFER_RECEIVE, ca_files, ends[1]);
    way_out();
    close(ends[1]);
    pthread_t t;
    if (pthread_create(&t, NULL, ca_way_read, d)) { close(ends[0]); free(d); way_drag_leave(of, p); return; }
    pthread_detach(t);
    way_dragged = NULL;                         /* the thread has it */
}

/* ---- X11, with the protocol XDND: the source sends messages to the window, and we answer each place. */
static struct {
    x_id source, window, time;                  /* 0 while nothing is dragged */
    int64_t number;
    double x, y;
    bool has_files, is_over, is_dropped, comes_in_pieces;
    kw_paths list;
} ca_x;
static void ca_x_tell(x_id kind, long flags, long action) {
    x_event m = { .message = { .type = X_MESSAGE, .window = ca_x.source, .kind = kind, .format = 32, .data = { .l = { (long)ca_x.window, flags } } } };
    /* Where the action is depends on the message. */
    m.message.data.l[kind == ATOM(XdndStatus) ? 4 : 2] = action;
    xl.XSendEvent(x.display, ca_x.source, 0, 0, &m);
}
static void x_takes(void) {
    if (!ca_x.source || ca_x.is_dropped) return;
    bool wants = ca_x.has_files && ca_x.is_over && kw_wants(ca_x.number);
    /* 2: it says each place, also in the same part of the window. */
    ca_x_tell(ATOM(XdndStatus), 2 | wants, wants ? (long)ATOM(XdndActionCopy) : 0);
}
static void ca_x_end(bool is_done) {
    if (ca_x.is_dropped) ca_x_tell(ATOM(XdndFinished), is_done, is_done ? (long)ATOM(XdndActionCopy) : 0);
    free(ca_x.list.text);
    memset(&ca_x, 0, sizeof ca_x);
}
static bool x_drag_said(const x_message* m) {
    bool is_place = m->kind == ATOM(XdndPosition), is_drop = m->kind == ATOM(XdndDrop), is_leave = m->kind == ATOM(XdndLeave);
    if (m->kind == ATOM(XdndEnter) && m->format == 32) {
        if (!x_choose(m->window)) return true;
        ca_x_end(false);
        ca_x.source = (x_id)m->data.l[0];
        ca_x.window = m->window;
        ca_x.number = kw_on->number;
        size_t n = 0;
        x_id* all = m->data.l[1] & 1 ? x_get(ca_x.source, ATOM(XdndTypeList), X_ATOM, &n) : NULL;
        for (size_t i = 0; i < n; i++) ca_x.has_files |= all[i] == x_atoms[A_FILES];
        if (all) xl.XFree(all);
        for (int i = 2; i < 5; i++) ca_x.has_files |= (x_id)m->data.l[i] == x_atoms[A_FILES];
        return true;
    }
    if (!is_place && !is_drop && !is_leave) return false;
    if (m->format != 32 || !ca_x.source || (x_id)m->data.l[0] != ca_x.source || ca_x.is_dropped) return true;
    if (is_place) {
        int root_x = (short)(m->data.l[2] >> 16 & 0xffff), root_y = (short)(m->data.l[2] & 0xffff), px, py;
        double to[2] = { 0, 0 };
        x_id inner;
        xl.XTranslateCoordinates(x.display, x.root, ca_x.window, root_x, root_y, &px, &py, &inner);
        pthread_mutex_lock(&ds_lock);
        ca_x.is_over = x_find(ca_x.window, px, py, root_x, root_y, to) == ON_WINDOW;
        pthread_mutex_unlock(&ds_lock);
        ca_x.x = to[0];
        ca_x.y = to[1];
        if (ca_x.has_files) kw_carry(ca_x.number, ca_x.x, ca_x.y, ca_x.is_over);
        x_takes();
        return true;
    }
    if (is_drop && ca_x.has_files && ca_x.is_over && kw_wants(ca_x.number)) {
        ca_x.is_dropped = true;
        xl.XDeleteProperty(x.display, x.board, ATOM(SAANRU_DROP));
        xl.XConvertSelection(x.display, ATOM(XdndSelection), x_atoms[A_FILES], ATOM(SAANRU_DROP), x.board, (x_id)m->data.l[2]);
        return true;
    }
    if (ca_x.has_files) kw_carry(ca_x.number, 0, 0, false);
    ca_x.is_dropped = is_drop;                  /* it waits for an answer to that */
    ca_x_end(false);
    return true;
}
/* The list, or a part of it: what is longer than a request comes in pieces, of which the last one is empty. */
static void x_drag_piece(bool is_first) {
    x_id type = 0;
    int format = 0;
    unsigned long n = 0, left = 0;
    unsigned char* data = NULL;
    if (!ca_x.is_dropped || (!is_first && !ca_x.comes_in_pieces)) return;
    bool is_good = !xl.XGetWindowProperty(x.display, x.board, ATOM(SAANRU_DROP), 0, LONG_MAX / 4, 1, 0, &type, &format, &n, &left, &data);
    if (is_first && is_good && type == ATOM(INCR)) { ca_x.comes_in_pieces = true; if (data) xl.XFree(data); return; }
    if (is_good && format == 8) for (unsigned long i = 0; i < n; i++) kw_path_byte(&ca_x.list, (char)data[i]);
    if (data) xl.XFree(data);
    if (is_good && n && ca_x.comes_in_pieces) return;
    ca_arrived(ca_x.number, ca_x.x, ca_x.y, ca_x.list.text, ca_x.list.n);
    ca_x_end(ca_x.list.n > 0);
}
static void x_drag_answered(const x_answer* a) {
    if (a->property) { x_drag_piece(true); return; }
    if (!ca_x.is_dropped) return;
    kw_carry(ca_x.number, 0, 0, false);
    ca_x_end(false);
}
