/* What a program on Linux and its desktop say to each other over D-Bus, besides what a window needs: notifications, the icon beside the
   clock with its menu (`StatusNotifierItem`, and `com.canonical.dbusmenu` for the menu), and a second start of the program.

   Calls from others are answered on the thread for D-Bus (`ds_talk`), which also has the icon. The thread of the program hands it a new one
   with `g_main_context_invoke`, and asks for notifications by itself, since it wants to know at once whether there are any. */

/* What a desktop knows the program by: also its `.desktop` file has this name. */
static const char* ds_app_id(void) { return kw_self.id && *kw_self.id ? kw_self.id : program_invocation_short_name; }

#define SE_BUS "org.freedesktop.DBus"
#define SE_APP "org.freedesktop.Application"
#define SE_NOTES "org.freedesktop.Notifications"
#define SE_NOTES_PATH "/org/freedesktop/Notifications"
#define SE_ICON "org.kde.StatusNotifierItem"
#define SE_ICON_PATH "/StatusNotifierItem"
#define SE_WATCHER "org.kde.StatusNotifierWatcher"
#define SE_MENU "com.canonical.dbusmenu"
#define SE_MENU_PATH "/MenuBar"
#define IN(type) "<arg direction='in' type='" type "'/>"
#define OUT(type) "<arg direction='out' type='" type "'/>"
#define CALL(name, args) "<method name='" name "'>" args "</method>"
#define HAS(name, type) "<property name='" name "' type='" type "' access='read'/>"
static const char se_xml[] = "<node><interface name='" SE_APP "'>"
    CALL("Activate", IN("a{sv}")) CALL("Open", IN("as") IN("a{sv}")) CALL("ActivateAction", IN("s") IN("av") IN("a{sv}"))
    "</interface><interface name='" SE_ICON "'>"
    HAS("Category", "s") HAS("Id", "s") HAS("Title", "s") HAS("Status", "s") HAS("WindowId", "i") HAS("IconThemePath", "s") HAS("IconName", "s") HAS("IconPixmap", "a(iiay)")
    HAS("OverlayIconName", "s") HAS("OverlayIconPixmap", "a(iiay)") HAS("AttentionIconName", "s") HAS("AttentionIconPixmap", "a(iiay)") HAS("AttentionMovieName", "s")
    HAS("ToolTip", "(sa(iiay)ss)") HAS("ItemIsMenu", "b") HAS("Menu", "o")
    CALL("ContextMenu", IN("i") IN("i")) CALL("Activate", IN("i") IN("i")) CALL("SecondaryActivate", IN("i") IN("i")) CALL("Scroll", IN("i") IN("s")) CALL("ProvideXdgActivationToken", IN("s"))
    "<signal name='NewTitle'/><signal name='NewIcon'/><signal name='NewToolTip'/><signal name='NewStatus'><arg type='s'/></signal></interface><interface name='" SE_MENU "'>"
    HAS("Version", "u") HAS("TextDirection", "s") HAS("Status", "s") HAS("IconThemePath", "as")
    CALL("GetLayout", IN("i") IN("i") IN("as") OUT("u") OUT("(ia{sv}av)")) CALL("GetGroupProperties", IN("ai") IN("as") OUT("a(ia{sv})")) CALL("GetProperty", IN("i") IN("s") OUT("v"))
    CALL("Event", IN("i") IN("s") IN("v") IN("u")) CALL("EventGroup", IN("a(isvu)") OUT("ai")) CALL("AboutToShow", IN("i") OUT("b")) CALL("AboutToShowGroup", IN("ai") OUT("ai") OUT("ai"))
    "<signal name='ItemsPropertiesUpdated'><arg type='a(ia{sv})'/><arg type='a(ias)'/></signal><signal name='LayoutUpdated'><arg type='u'/><arg type='i'/></signal>"
    "<signal name='ItemActivationRequested'><arg type='i'/><arg type='u'/></signal></interface></node>";
#undef IN
#undef OUT
#undef CALL
#undef HAS
static void* se_interface(const char* name) {
    static void* all;                           /* stays as long as the program */
    at_load();
    if (!all) all = at_g.g_dbus_node_info_new_for_xml(se_xml, NULL);
    return at_g.g_dbus_node_info_lookup_interface(all, name);
}
static bool se_is(const char* a, const char* b) { return !strcmp(a, b); }
/* What a name on the bus has said: 1 if it is ours now, 3 if somebody else has it, 0 for no answer. */
static uint32_t se_take_name(const char* name) {
    void* v = ds_g.g_dbus_connection_call_sync(ds_bus, SE_BUS, "/org/freedesktop/DBus", SE_BUS, "RequestName", at_g.g_variant_new("(su)", name, 4u), "(u)", 0, 5000, NULL, NULL);
    if (!v) return 0;
    void* code = ds_g.g_variant_get_child_value(v, 0);
    uint32_t is = ds_g.g_variant_get_uint32(code);
    ds_g.g_variant_unref(code);
    ds_g.g_variant_unref(v);
    return is;
}

/* ---- The window comes to the front. A `token` of the desktop says that the user wanted that. */
static char* se_token;                          /* the last one, with `ds_lock`, for what comes right after it */
static void se_front_now(void* of) {
    kw_on = &kw_first;
    pthread_mutex_lock(&ds_lock);
    bool is_open = ds_is_open;
    pthread_mutex_unlock(&ds_lock);
    if (is_open && ds->front) ds->front(of);
    free(of);
}
static void se_front(char* token) { ds_do(se_front_now, token); }
static void se_keep_token(const char* token) {
    pthread_mutex_lock(&ds_lock);
    free(se_token);
    se_token = strdup(token);
    pthread_mutex_unlock(&ds_lock);
}
static char* se_take_token(void) {
    pthread_mutex_lock(&ds_lock);
    char* token = se_token;
    se_token = NULL;
    pthread_mutex_unlock(&ds_lock);
    return token;
}
void kw_quit(void) { kw_push((kw_event){ .kind = EV_QUIT }); }
void kw_to_front(void) {
    if (ds_is_play) printf("to front\n"); else se_front(se_take_token());
}

/* ---- A second start of a program in a bundle. The first one has the `id` as its name on the bus, and gets what the other one was started with:
   `org.freedesktop.Application`, as the desktop itself would call it. */
static void se_app_call(void* c, const char* who, const char* path, const char* interface, const char* name, void* with, void* call, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)of;
    bool is_open = se_is(name, "Open"), is_action = se_is(name, "ActivateAction");
    void* more = ds_g.g_variant_get_child_value(with, is_action ? 2 : is_open ? 1 : 0);
    char* token = NULL;
    for (int i = 0; i < 2 && !token; i++) {
        void* v = ds_g.g_variant_lookup_value(more, i ? "desktop-startup-id" : "activation-token", "s");
        if (v) { token = strdup(ds_g.g_variant_get_string(v, NULL)); ds_g.g_variant_unref(v); }
    }
    ds_g.g_variant_unref(more);
    if (is_open) {
        void* uris = ds_g.g_variant_get_child_value(with, 0);
        kw_paths all = { 0 };
        for (size_t i = 0; i < ds_g.g_variant_n_children(uris); i++) {
            void* v = ds_g.g_variant_get_child_value(uris, i);
            const char* uri = ds_g.g_variant_get_string(v, NULL);
            char* file = !strncmp(uri, "file:", 5) ? ds_g.g_filename_from_uri(uri, NULL, NULL) : NULL;
            kw_add_path(&all, file ? file : uri, strlen(file ? file : uri), false);
            ds_g.g_free(file);
            ds_g.g_variant_unref(v);
        }
        ds_g.g_variant_unref(uris);
        if (all.text) kw_opened_with(all.text); else kw_reopened();
    } else if (!is_action) kw_reopened();
    se_front(token);
    at_g.g_dbus_method_invocation_return_value(call, NULL);
}
static const at_calls se_app_calls = { .call = se_app_call };

/* The bytes of a text as `kw_add_path` wrote it, up to the end of the line. */
static char* se_line(const char** at) {
    size_t n = strcspn(*at, "\n"), m = 0;
    char* out = malloc(n + 1);
    if (!out) abort();
    for (size_t i = 0; i < n; i++) {
        bool is_number = (*at)[i] == '%' && i + 2 < n;
        out[m++] = is_number ? (char)((*at)[i + 1] == '0' ? '\n' : '%') : (*at)[i];
        if (is_number) i += 2;
    }
    out[m] = 0;
    *at += n + ((*at)[n] == '\n');
    return out;
}
/* A path as an address, and a link as it is. */
static void se_add_uri(void* list, const char* what) {
    static const char hex[] = "0123456789ABCDEF";
    if (*what != '/') {
        char* valid = at_g.g_utf8_make_valid(what, -1);
        at_g.g_variant_builder_add(list, "s", valid);
        ds_g.g_free(valid);
        return;
    }
    char* out = malloc(strlen(what) * 3 + 8);
    if (!out) abort();
    size_t n = (size_t)sprintf(out, "file://");
    for (const unsigned char* p = (const unsigned char*)what; *p; p++) {
        bool is_plain = (*p >= 'a' && *p <= 'z') || (*p >= 'A' && *p <= 'Z') || (*p >= '0' && *p <= '9') || strchr("/-_.~", *p);
        if (is_plain) out[n++] = (char)*p; else { out[n++] = '%'; out[n++] = hex[*p >> 4]; out[n++] = hex[*p & 15]; }
    }
    out[n] = 0;
    at_g.g_variant_builder_add(list, "s", out);
    free(out);
}
static bool se_wants_name(void) { return kw_self.is_bundled && (kw_self.opens || kw_self.reopens) && kw_self.id && *kw_self.id; }
/* Before the window opens. The first one gets the message and this one ends, or this is the first one from here on. */
static void se_claim(void) {
    if (!se_wants_name()) return;
    void* info = se_interface(SE_APP);
    char path[300] = "/";
    snprintf(path + 1, sizeof path - 1, "%s", kw_self.id);
    for (char* p = path; *p; p++) if (*p == '.') *p = '/'; else if (*p == '-') *p = '_';
    /* It answers before anybody can find it. */
    at_g.g_dbus_connection_register_object(ds_bus, path, info, &se_app_calls, NULL, NULL, NULL);
    if (se_take_name(kw_self.id) != 3) return;
    void* more = at_g.g_variant_builder_new("a{sv}");
    const char* tokens[] = { "XDG_ACTIVATION_TOKEN", "activation-token", "DESKTOP_STARTUP_ID", "desktop-startup-id" };
    for (int i = 0; i < 4; i += 2) {
        const char* token = getenv(tokens[i]);
        if (token && *token && at_g.g_utf8_validate(token, -1, NULL)) at_g.g_variant_builder_add(more, "{sv}", tokens[i + 1], at_g.g_variant_new("s", token));
    }
    void* platform = at_g.g_variant_builder_end(more);
    at_g.g_variant_builder_unref(more);
    void* done;
    if (*kw_self.given && kw_self.opens) {
        void* list = at_g.g_variant_builder_new("as");
        for (const char* p = kw_self.given; *p;) { char* what = se_line(&p); se_add_uri(list, what); free(what); }
        void* uris = at_g.g_variant_builder_end(list);
        at_g.g_variant_builder_unref(list);
        done = ds_g.g_dbus_connection_call_sync(ds_bus, kw_self.id, path, SE_APP, "Open", at_g.g_variant_new("(@as@a{sv})", uris, platform), NULL, 0, 5000, NULL, NULL);
    } else done = ds_g.g_dbus_connection_call_sync(ds_bus, kw_self.id, path, SE_APP, "Activate", at_g.g_variant_new("(@a{sv})", platform), NULL, 0, 5000, NULL, NULL);
    /* One that hangs answers nothing, and then the user gets a window from this one. */
    if (!done) return;
    fflush(NULL);
    _exit(0);
}

/* ---- Notifications. */
static uint32_t se_notes[64];                   /* the numbers of the last ones, with `ds_lock` */
static size_t se_note_count;
static void se_note_said(void* c, const char* who, const char* path, const char* interface, const char* what, void* with, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)of;
    bool is_token = se_is(what, "ActivationToken");
    if (!is_token && !se_is(what, "ActionInvoked")) return;
    void* number = ds_g.g_variant_get_child_value(with, 0), *text = ds_g.g_variant_get_child_value(with, 1);
    bool is_own = false;
    pthread_mutex_lock(&ds_lock);
    for (size_t i = 0; i < se_note_count && i < 64; i++) is_own |= se_notes[i] == ds_g.g_variant_get_uint32(number);
    pthread_mutex_unlock(&ds_lock);
    if (is_own && is_token) se_keep_token(ds_g.g_variant_get_string(text, NULL));
    else if (is_own) { kw_reopened(); se_front(se_take_token()); }
    ds_g.g_variant_unref(text);
    ds_g.g_variant_unref(number);
}
static int se_hear_notes(void* of) {
    (void)of;
    ds_g.g_dbus_connection_signal_subscribe(ds_bus, SE_NOTES, SE_NOTES, NULL, SE_NOTES_PATH, NULL, 0, se_note_said, NULL, NULL);
    return 0;
}
static char* se_valid(const char* p, int64_t n) { return at_g.g_utf8_make_valid(p, (ssize_t)n); }
bool kw_notify(const char* title, int64_t n, const char* text, int64_t m) {
    if (ds_is_play) { printf("notify: %.*s: %.*s\n", (int)n, title, (int)m, text); return true; }
    if (!ds_bus) return false;
    at_load();
    static bool hears;
    if (!hears) { hears = true; ds_g.g_main_context_invoke(ds_bus_context, se_hear_notes, NULL); }
    char* first = se_valid(title, n), *plain = se_valid(text, m);
    /* Most of them read the text as marks, of which it has none. */
    size_t room = 0, count = 0;
    char* second = NULL;
    for (const char* p = plain; *p; p++) {
        const char* as = *p == '&' ? "&amp;" : *p == '<' ? "&lt;" : *p == '>' ? "&gt;" : NULL;
        for (size_t i = 0; as ? as[i] != 0 : i < 1; i++) { second = kw_grown(second, count + 1, &room, 1); second[count++] = as ? as[i] : *p; second[count] = 0; }
    }
    void* v = ds_g.g_dbus_connection_call_sync(ds_bus, SE_NOTES, SE_NOTES_PATH, SE_NOTES, "Notify",
        ds_g.g_variant_new_parsed("(%s, uint32 0, %s, %s, %s, ['default', ''], {'desktop-entry': <%s>}, int32 -1)", ds_app_id(), ds_app_id(), first, second ? second : "", ds_app_id()), "(u)", 0, 2000, NULL, NULL);
    ds_g.g_free(first);
    ds_g.g_free(plain);
    free(second);
    if (!v) return false;
    void* number = ds_g.g_variant_get_child_value(v, 0);
    pthread_mutex_lock(&ds_lock);
    se_notes[se_note_count++ % 64] = ds_g.g_variant_get_uint32(number);
    pthread_mutex_unlock(&ds_lock);
    ds_g.g_variant_unref(number);
    ds_g.g_variant_unref(v);
    return true;
}
/* No desktop says whether it shows one, and most do not. */
bool kw_badge(int64_t n) { (void)n; return false; }

/* ---- The icon beside the clock. */
typedef struct { uint8_t* bgra; int side; } se_picture;
typedef struct {
    ds_entries all;
    int64_t node, ident;
    char* name;
    bool is_pressed;
    se_picture icons[3];                        /* of several sizes; without one it is that of the program */
    struct { char* p; size_t n; } *files;       /* a PNG for each line that has an icon */
} se_tray;
/* Of the thread for D-Bus, or of the main thread in a test. */
static se_tray* se_now;
static uint32_t se_layout_number = 1;
static bool se_has_objects, se_has_name;
static char se_name[64];
static void se_forget(se_tray* t) {
    if (!t) return;
    if (t->files) for (size_t i = 0; i < t->all.count; i++) free(t->files[i].p);
    free(t->files);
    for (int i = 0; i < 3; i++) free(t->icons[i].bgra);
    free(t->name);
    ds_forget(&t->all);
    free(t);
}
/* Lines are known by the numbers of their elements, so one that the user presses is the right one also when the menu has changed since. */
static int se_id(const se_tray* t, int64_t at) { return at < 0 ? 0 : t->all.all[at].kind == IT_SEPARATOR ? (1 << 30) + (int)at : (int)(t->all.all[at].ident % (1 << 30)) + 1; }
static int64_t se_find(const se_tray* t, int id) {
    for (size_t i = 0; t && i < t->all.count; i++) if (se_id(t, (int64_t)i) == id) return (int64_t)i;
    return -1;
}
static void* se_bytes(const void* p, size_t n) {
    void* list = at_g.g_variant_builder_new("ay");
    for (size_t i = 0; i < n; i++) at_g.g_variant_builder_add(list, "y", ((const uint8_t*)p)[i]);
    void* v = at_g.g_variant_builder_end(list);
    at_g.g_variant_builder_unref(list);
    return v;
}
static void* se_pictures(void) {
    void* list = at_g.g_variant_builder_new("a(iiay)");
    for (int i = 0; se_now && i < 3; i++) {
        const se_picture* p = &se_now->icons[i];
        if (!p->bgra) continue;
        size_t n = (size_t)p->side * (size_t)p->side * 4;
        uint8_t* argb = malloc(n);
        if (!argb) abort();
        /* Alpha first, and colors that are not times alpha. */
        for (size_t k = 0; k < n; k += 4) {
            int a = p->bgra[k + 3];
            argb[k] = (uint8_t)a;
            for (int c = 0; c < 3; c++) argb[k + 1 + (size_t)c] = (uint8_t)(a ? kw_least((p->bgra[k + 2 - (size_t)c] * 255 + a / 2) / a, 255) : 0);
        }
        at_g.g_variant_builder_add(list, "(ii@ay)", p->side, p->side, se_bytes(argb, n));
        free(argb);
    }
    void* v = at_g.g_variant_builder_end(list);
    at_g.g_variant_builder_unref(list);
    return v;
}
static void* se_text(const char* s) { char* valid = at_g.g_utf8_make_valid(s, -1); void* v = at_g.g_variant_new("s", valid); ds_g.g_free(valid); return v; }
static void* se_icon_get(void* c, const char* who, const char* path, const char* interface, const char* name, ds_gerror** e, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)e; (void)of;
    const char* title = se_now ? se_now->name : "";
    if (se_is(name, "Category")) return se_text("ApplicationStatus");
    if (se_is(name, "Id")) return se_text(ds_app_id());
    if (se_is(name, "Title")) return se_text(title);
    if (se_is(name, "Status")) return se_text(se_now ? "Active" : "Passive");
    if (se_is(name, "WindowId")) return at_g.g_variant_new("i", 0);
    if (se_is(name, "IconName")) return se_text(se_now && !se_now->icons[0].bgra ? ds_app_id() : "");
    if (se_is(name, "IconPixmap")) return se_pictures();
    if (se_is(name, "ToolTip")) { char* s = at_g.g_utf8_make_valid(title, -1); void* v = ds_g.g_variant_new_parsed("('', @a(iiay) [], %s, '')", s); ds_g.g_free(s); return v; }
    if (se_is(name, "ItemIsMenu")) return at_g.g_variant_new("b", se_now && !se_now->is_pressed);
    if (se_is(name, "Menu")) return at_g.g_variant_new("o", SE_MENU_PATH);
    if (strstr(name, "Pixmap")) return ds_g.g_variant_new_parsed("@a(iiay) []");
    return se_text("");
}
static void se_icon_call(void* c, const char* who, const char* path, const char* interface, const char* name, void* with, void* call, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)of;
    if (se_is(name, "ProvideXdgActivationToken")) {
        void* v = ds_g.g_variant_get_child_value(with, 0);
        se_keep_token(ds_g.g_variant_get_string(v, NULL));
        ds_g.g_variant_unref(v);
    }
    if (se_is(name, "Activate") && se_now && se_now->is_pressed) kw_push((kw_event){ .kind = EV_MENU, .key = se_now->node, .mods = se_now->ident });
    at_g.g_dbus_method_invocation_return_value(call, NULL);
}
static const at_calls se_icon_calls = { .call = se_icon_call, .get = se_icon_get };

/* What a line of the menu is. `_` says which letter opens it, and two of them are one. */
static void* se_line_is(int64_t at) {
    void* all = at_g.g_variant_builder_new("a{sv}");
#define SAY(name, v) at_g.g_variant_builder_add(all, "{sv}", name, v)
    if (at < 0) SAY("children-display", se_text("submenu"));
    else {
        const ds_entry* e = &se_now->all.all[at];
        if (e->kind == IT_SEPARATOR) SAY("type", se_text("separator"));
        else {
            char* label = malloc(strlen(e->title) * 2 + 1), *to = label;
            if (!label) abort();
            for (const char* p = e->title; *p; p++) { if (*p == '_') *to++ = '_'; *to++ = *p; }
            *to = 0;
            SAY("label", se_text(label));
            free(label);
            SAY("enabled", at_g.g_variant_new("b", !e->disabled));
            if (e->kind == IT_MENU) SAY("children-display", se_text("submenu"));
            else {
                SAY("toggle-type", se_text(e->checked ? "checkmark" : ""));
                SAY("toggle-state", at_g.g_variant_new("i", e->checked ? 1 : -1));
            }
            if (se_now->files[at].p) SAY("icon-data", se_bytes(se_now->files[at].p, se_now->files[at].n));
        }
    }
#undef SAY
    void* v = at_g.g_variant_builder_end(all);
    at_g.g_variant_builder_unref(all);
    return v;
}
static void* se_layout(int64_t at, int depth) {
    void* inside = at_g.g_variant_builder_new("av");
    for (size_t i = 0; depth && se_now && i < se_now->all.count; i++) if (se_now->all.all[i].around == at) at_g.g_variant_builder_add(inside, "v", se_layout((int64_t)i, depth - 1));
    void* all = at_g.g_variant_builder_end(inside);
    at_g.g_variant_builder_unref(inside);
    return at_g.g_variant_new("(i@a{sv}@av)", at < 0 ? 0 : se_id(se_now, at), se_line_is(at), all);
}
/* Something happened to a line: only a click counts. */
static void se_event(void* id, void* what) {
    int64_t at = se_is(ds_g.g_variant_get_string(what, NULL), "clicked") ? se_find(se_now, ds_g.g_variant_get_int32(id)) : -1;
    if (at < 0) return;
    const ds_entry* e = &se_now->all.all[at];
    if (e->kind == IT_ITEM && !e->disabled) kw_push((kw_event){ .kind = EV_MENU, .key = e->node, .mods = e->ident });
}
static void se_menu_call(void* c, const char* who, const char* path, const char* interface, const char* name, void* with, void* call, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)of;
    void* first = ds_g.g_variant_get_child_value(with, 0), *second = ds_g.g_variant_n_children(with) > 1 ? ds_g.g_variant_get_child_value(with, 1) : NULL;
    void* out = NULL;
    bool is_wrong = false;
    if (se_is(name, "GetLayout")) {
        int id = ds_g.g_variant_get_int32(first);
        int64_t at = se_find(se_now, id);
        if (at < 0 && id) is_wrong = true;
        else out = at_g.g_variant_new("(u@(ia{sv}av))", se_layout_number, se_layout(at, ds_g.g_variant_get_int32(second)));
    } else if (se_is(name, "GetGroupProperties")) {
        void* all = at_g.g_variant_builder_new("a(ia{sv})");
        size_t n = ds_g.g_variant_n_children(first);
        /* None means all of them. */
        for (size_t i = 0; se_now && i < (n ? n : se_now->all.count); i++) {
            void* v = n ? ds_g.g_variant_get_child_value(first, i) : NULL;
            int id = v ? ds_g.g_variant_get_int32(v) : se_id(se_now, (int64_t)i);
            int64_t at = se_find(se_now, id);
            if (at >= 0 || !id) at_g.g_variant_builder_add(all, "(i@a{sv})", id, se_line_is(at));
            if (v) ds_g.g_variant_unref(v);
        }
        out = at_g.g_variant_new("(@a(ia{sv}))", at_g.g_variant_builder_end(all));
        at_g.g_variant_builder_unref(all);
    } else if (se_is(name, "GetProperty")) {
        int id = ds_g.g_variant_get_int32(first);
        int64_t at = se_find(se_now, id);
        void* all = at >= 0 || (!id && se_now) ? se_line_is(at) : NULL;
        void* v = all ? ds_g.g_variant_lookup_value(all, ds_g.g_variant_get_string(second, NULL), NULL) : NULL;
        if (v) { out = at_g.g_variant_new("(v)", v); ds_g.g_variant_unref(v); } else is_wrong = true;
        if (all) ds_g.g_variant_unref(all);
    } else if (se_is(name, "Event")) se_event(first, second);
    else if (se_is(name, "EventGroup")) {
        for (size_t i = 0; i < ds_g.g_variant_n_children(first); i++) {
            void* one = ds_g.g_variant_get_child_value(first, i), *id = ds_g.g_variant_get_child_value(one, 0), *what = ds_g.g_variant_get_child_value(one, 1);
            se_event(id, what);
            ds_g.g_variant_unref(what);
            ds_g.g_variant_unref(id);
            ds_g.g_variant_unref(one);
        }
        out = ds_g.g_variant_new_parsed("(@ai [],)");
    } else if (se_is(name, "AboutToShow")) out = at_g.g_variant_new("(b)", 0);
    else out = ds_g.g_variant_new_parsed("(@ai [], @ai [])");
    if (is_wrong) at_g.g_dbus_method_invocation_return_dbus_error(call, SE_BUS ".Error.InvalidArgs", "there is none");
    else at_g.g_dbus_method_invocation_return_value(call, out);
    if (second) ds_g.g_variant_unref(second);
    ds_g.g_variant_unref(first);
}
static void* se_menu_get(void* c, const char* who, const char* path, const char* interface, const char* name, ds_gerror** e, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)e; (void)of;
    if (se_is(name, "Version")) return at_g.g_variant_new("u", 3u);
    if (se_is(name, "TextDirection")) return se_text("ltr");
    if (se_is(name, "Status")) return se_text("normal");
    return ds_g.g_variant_new_parsed("@as []");
}
static const at_calls se_menu_calls = { .call = se_menu_call, .get = se_menu_get };

static void se_registered(void* c, void* result, void* of) {
    (void)of;
    void* v = at_g.g_dbus_connection_call_finish(c, result, NULL);
    if (v) ds_g.g_variant_unref(v);
}
/* What shows such icons gets it. It can also come later, or again. */
static void se_register(void) {
    if (se_now && se_has_name) at_g.g_dbus_connection_call(ds_bus, SE_WATCHER, "/StatusNotifierWatcher", SE_WATCHER, "RegisterStatusNotifierItem", at_g.g_variant_new("(s)", se_name), NULL, 1, -1, NULL, se_registered, NULL);
}
static void se_watcher_changed(void* c, const char* who, const char* path, const char* interface, const char* what, void* with, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)what; (void)of;
    void* now = ds_g.g_variant_get_child_value(with, 2);
    if (*ds_g.g_variant_get_string(now, NULL)) se_register();
    ds_g.g_variant_unref(now);
}
static void se_signal(const char* path, const char* interface, const char* what, void* with) { at_g.g_dbus_connection_emit_signal(ds_bus, NULL, path, interface, what, with, NULL); }
static int se_show_tray(void* of) {
    se_tray* old = se_now;
    se_now = of;
    if (!se_has_objects) {
        se_has_objects = true;
        at_g.g_dbus_connection_register_object(ds_bus, SE_ICON_PATH, se_interface(SE_ICON), &se_icon_calls, NULL, NULL, NULL);
        at_g.g_dbus_connection_register_object(ds_bus, SE_MENU_PATH, se_interface(SE_MENU), &se_menu_calls, NULL, NULL, NULL);
        ds_g.g_dbus_connection_signal_subscribe(ds_bus, SE_BUS, SE_BUS, "NameOwnerChanged", "/org/freedesktop/DBus", SE_WATCHER, 0, se_watcher_changed, NULL, NULL);
        snprintf(se_name, sizeof se_name, SE_ICON "-%d-1", (int)getpid());
    }
    se_layout_number++;
    if (!of && se_has_name) {
        /* Whoever shows it takes it away with its name. */
        void* v = ds_g.g_dbus_connection_call_sync(ds_bus, SE_BUS, "/org/freedesktop/DBus", SE_BUS, "ReleaseName", at_g.g_variant_new("(s)", se_name), "(u)", 0, 5000, NULL, NULL);
        if (v) ds_g.g_variant_unref(v);
        se_has_name = false;
    } else if (of && !se_has_name) {
        se_has_name = se_take_name(se_name) == 1;
        se_register();
    } else if (of) {
        se_signal(SE_ICON_PATH, SE_ICON, "NewTitle", NULL);
        se_signal(SE_ICON_PATH, SE_ICON, "NewToolTip", NULL);
        se_signal(SE_ICON_PATH, SE_ICON, "NewIcon", NULL);
        se_signal(SE_MENU_PATH, SE_MENU, "LayoutUpdated", at_g.g_variant_new("(ui)", se_layout_number, 0));
    }
    se_forget(old);
    return 0;
}
/* In a test, on the main thread: nothing is shown, and `icons[0].side` is the number of the icon. */
static void se_show_played(void* of) { se_forget(se_now); se_now = of; }
static void sys_play_tray(const char* item, bool is_press) {
    if (!se_now) { printf("tray: there is none\n"); return; }
    int64_t node = -1, ident = 0;
    if (is_press) { if (se_now->is_pressed) { node = se_now->node; ident = se_now->ident; } else printf("tray: a press opens the menu\n"); }
    else if (!*item) {
        printf("tray %s", se_now->name);
        if (se_now->icons[0].side >= 0) printf(" (icon %d)", se_now->icons[0].side);
        printf("\n");
        ds_say_entries(&se_now->all);
    } else {
        const ds_entry* e = ds_titled(&se_now->all, item);
        if (!e) printf("tray: no %s\n", item); else if (e->disabled) printf("tray: disabled\n"); else { node = e->node; ident = e->ident; }
    }
    if (node >= 0) kw_push((kw_event){ .kind = EV_MENU, .key = node, .mods = ident });
}
/* Only for the thread of the program, which has all icons. */
static uint8_t* se_draw(int64_t icon, int side, int64_t color) {
    if (icon < 0 || icon >= kw_icon_count) return NULL;
    const int64_t* v = kw_icon_numbers + kw_icon_at[icon];
    double by = side / (double)(v[0] > v[1] ? v[0] : v[1]);
    int w = (int)lround((double)v[0] * by), h = (int)lround((double)v[1] * by), left = (side - w) / 2, top = (side - h) / 2;
    bool has_color = v[2];
    uint8_t* out = calloc((size_t)side * (size_t)side, 4);
    uint8_t* own = calloc((size_t)(w > 0 ? w : 1) * (size_t)(h > 0 ? h : 1), has_color ? 4 : 1);
    if (!out || !own) abort();
    if (w > 0 && h > 0) sys_icon(own, w, h, has_color, v, has_color ? color : 0xff);
    for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
        uint8_t* to = out + ((size_t)(y + top) * (size_t)side + (size_t)(x + left)) * 4;
        size_t from = (size_t)y * (size_t)w + (size_t)x;
        if (has_color) memcpy(to, own + from * 4, 4);
        else {
            int a = own[from];
            for (int c = 0; c < 3; c++) to[c] = (uint8_t)(((color >> (8 * (c + 1)) & 255) * a + 127) / 255);
            to[3] = (uint8_t)a;
        }
    }
    free(own);
    return out;
}
void kw_tray(int64_t node, int64_t ident, const char* name, int64_t n, int64_t icon, bool is_pressed) {
    se_tray* t = calloc(1, sizeof *t);
    if (!t || !(t->name = strndup(name, (size_t)n))) abort();
    t->all = ds_next_entries;
    ds_next_entries = (ds_entries){ 0 };
    t->node = node;
    t->ident = ident;
    t->is_pressed = is_pressed;
    if (ds_is_play) { t->icons[0].side = (int)icon; ds_do(se_show_played, t); return; }
    if (!ds_bus) { se_forget(t); return; }
    at_load();
    /* The bar of GNOME is dark whatever the windows are. Nobody says what color the others have. */
    const char* desktop = getenv("XDG_CURRENT_DESKTOP");
    int64_t dark = 0x2e3436ff, light = 0xffffffff, color = kw_dark() || (desktop && strstr(desktop, "GNOME")) ? light : dark;
    static const int sides[3] = { 22, 32, 64 };
    for (int i = 0; i < 3; i++) t->icons[i] = (se_picture){ se_draw(icon, sides[i], color), sides[i] };
    t->files = calloc(t->all.count + 1, sizeof *t->files);
    if (!t->files) abort();
    for (size_t i = 0; i < t->all.count; i++) {
        uint8_t* bgra = se_draw(t->all.all[i].icon, 32, kw_dark() ? light : dark);
        if (!bgra) continue;
        sys_open_pictures();
        t->files[i].p = sys_encode(bgra, 32, 32, -1, &t->files[i].n);
        free(bgra);
    }
    ds_g.g_main_context_invoke(ds_bus_context, se_show_tray, t);
}
void kw_no_tray(void) {
    if (ds_is_play) ds_do(se_show_played, NULL);
    else if (ds_bus) ds_g.g_main_context_invoke(ds_bus_context, se_show_tray, NULL);
}
