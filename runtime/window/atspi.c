/* Screen readers such as Orca, and other programs that use a window on Linux for its user: AT-SPI2, which is
   D-Bus on a bus of its own. What is in the window comes from `desktop.c`: the items of the program (`ds_items`), and
   the menus and questions that we draw ourselves.

   All of it runs on the thread for D-Bus. While the desktop says that nobody needs it (`org.a11y.Status`), nothing is
   loaded, sent or handed out here. While tools are allowed but none listens, the program hands its items out only when one asks.

   The thread keeps what is in all windows as a tree of nodes (`at_now`). When there are new items or menus it makes another
   tree, tells the others what differs, and forgets the old one. Every answer comes from the last tree, without a lock.
   A window can go at any time, so it knows them by their numbers, and has one as `kw_on` only while it has `ds_lock`. */
#include <stdatomic.h>
#include <sys/socket.h>

/* ---- What GLib has for this. It is loaded with the first reader. */
#define AT_GLIB(X) \
    X(void*, g_malloc, (size_t n)) \
    X(char*, g_utf8_make_valid, (const char* s, ssize_t n)) \
    X(int, g_utf8_validate, (const char* s, ssize_t n, const char** end)) \
    X(void*, g_variant_new, (const char* format, ...)) \
    X(void, g_variant_get, (void* v, const char* format, ...)) \
    X(void*, g_variant_builder_new, (const char* type)) \
    X(void, g_variant_builder_add, (void* b, const char* format, ...)) \
    X(void, g_variant_builder_open, (void* b, const char* type)) \
    X(void, g_variant_builder_close, (void* b)) \
    X(void*, g_variant_builder_end, (void* b)) \
    X(void, g_variant_builder_unref, (void* b)) \
    X(void, g_set_error_literal, (ds_gerror** e, unsigned int domain, int code, const char* message))
#define AT_GIO(X) \
    X(unsigned int, g_dbus_error_quark, (void)) \
    X(void*, g_dbus_node_info_new_for_xml, (const char* xml, ds_gerror** e)) \
    X(void*, g_dbus_node_info_lookup_interface, (void* info, const char* name)) \
    X(void*, g_dbus_interface_info_ref, (void* info)) \
    X(void*, g_dbus_connection_new_for_address_sync, (const char* address, int flags, void* observer, void* cancel, ds_gerror** e)) \
    X(void*, g_dbus_connection_new_sync, (void* stream, const char* guid, int flags, void* observer, void* cancel, ds_gerror** e)) \
    X(int, g_dbus_connection_close_sync, (void* c, void* cancel, ds_gerror** e)) \
    X(unsigned int, g_dbus_connection_register_subtree, (void* c, const char* path, const at_subtree* calls, int flags, void* of, void (*gone)(void*), ds_gerror** e)) \
    X(unsigned int, g_dbus_connection_register_object, (void* c, const char* path, void* info, const at_calls* calls, void* of, void (*gone)(void*), ds_gerror** e)) \
    X(int, g_dbus_connection_emit_signal, (void* c, const char* to, const char* path, const char* interface, const char* what, void* with, ds_gerror** e)) \
    X(void, g_dbus_connection_call, (void* c, const char* who, const char* path, const char* interface, const char* what, void* with, const char* type, int flags, int most, void* cancel, void (*then)(void* c, void* result, void* of), void* of)) \
    X(void*, g_dbus_connection_call_finish, (void* c, void* result, ds_gerror** e)) \
    X(void, g_dbus_method_invocation_return_value, (void* call, void* v)) \
    X(void, g_dbus_method_invocation_return_dbus_error, (void* call, const char* name, const char* message)) \
    X(char*, g_dbus_generate_guid, (void)) \
    X(void*, g_socket_new_from_fd, (int file, ds_gerror** e)) \
    X(void*, g_socket_connection_factory_create_connection, (void* socket))
#define AT_GOBJECT(X) X(void, g_object_unref, (void* o))
typedef struct {
    void (*call)(void* c, const char* who, const char* path, const char* interface, const char* name, void* with, void* call, void* of);
    void* (*get)(void* c, const char* who, const char* path, const char* interface, const char* name, ds_gerror** e, void* of);
    int (*set)(void* c, const char* who, const char* path, const char* interface, const char* name, void* v, ds_gerror** e, void* of);
    void* none[8];
} at_calls;
typedef struct {
    char** (*list)(void* c, const char* who, const char* path, void* of);
    void** (*interfaces)(void* c, const char* who, const char* path, const char* node, void* of);
    const at_calls* (*calls)(void* c, const char* who, const char* path, const char* interface, const char* node, void** out, void* of);
    void* none[8];
} at_subtree;
static struct { AT_GLIB(DS_FIELD) AT_GIO(DS_FIELD) AT_GOBJECT(DS_FIELD) } at_g;

enum { IF_ACCESSIBLE = 1, IF_APPLICATION = 2, IF_COMPONENT = 4, IF_ACTION = 8, IF_TEXT = 16, IF_EDITABLE = 32, IF_SELECTION = 64, IF_VALUE = 128, IF_COUNT = 8 };
#define A11Y "org.a11y.atspi."
static const char* const at_names[IF_COUNT] = { A11Y "Accessible", A11Y "Application", A11Y "Component", A11Y "Action", A11Y "Text", A11Y "EditableText", A11Y "Selection", A11Y "Value" };
static void* at_infos[IF_COUNT], *at_cache_info;
#define IN(type) "<arg direction='in' type='" type "'/>"
#define OUT(type) "<arg direction='out' type='" type "'/>"
#define CALL(name, args) "<method name='" name "'>" args "</method>"
#define HAS(name, type) "<property name='" name "' type='" type "' access='read'/>"
#define PART(name) OUT(name) OUT("i") OUT("i")
static const char at_xml[] = "<node><interface name='" A11Y "Accessible'>"
    HAS("Name", "s") HAS("Description", "s") HAS("Parent", "(so)") HAS("ChildCount", "i") HAS("Locale", "s") HAS("AccessibleId", "s") HAS("HelpText", "s")
    CALL("GetChildAtIndex", IN("i") OUT("(so)")) CALL("GetChildren", OUT("a(so)")) CALL("GetIndexInParent", OUT("i")) CALL("GetRelationSet", OUT("a(ua(so))"))
    CALL("GetRole", OUT("u")) CALL("GetRoleName", OUT("s")) CALL("GetLocalizedRoleName", OUT("s")) CALL("GetState", OUT("au")) CALL("GetAttributes", OUT("a{ss}"))
    CALL("GetApplication", OUT("(so)")) CALL("GetInterfaces", OUT("as"))
    "</interface><interface name='" A11Y "Application'>"
    HAS("ToolkitName", "s") HAS("Version", "s") HAS("AtspiVersion", "s") "<property name='Id' type='i' access='readwrite'/>" CALL("GetLocale", IN("u") OUT("s"))
    "</interface><interface name='" A11Y "Component'>"
    CALL("Contains", IN("i") IN("i") IN("u") OUT("b")) CALL("GetAccessibleAtPoint", IN("i") IN("i") IN("u") OUT("(so)")) CALL("GetExtents", IN("u") OUT("(iiii)"))
    CALL("GetPosition", IN("u") OUT("i") OUT("i")) CALL("GetSize", OUT("i") OUT("i")) CALL("GetLayer", OUT("u")) CALL("GetMDIZOrder", OUT("n")) CALL("GrabFocus", OUT("b"))
    CALL("GetAlpha", OUT("d")) CALL("SetExtents", IN("i") IN("i") IN("i") IN("i") IN("u") OUT("b")) CALL("SetPosition", IN("i") IN("i") IN("u") OUT("b"))
    CALL("SetSize", IN("i") IN("i") OUT("b")) CALL("ScrollTo", IN("u") OUT("b")) CALL("ScrollToPoint", IN("u") IN("i") IN("i") OUT("b"))
    "</interface><interface name='" A11Y "Action'>"
    HAS("NActions", "i") CALL("GetDescription", IN("i") OUT("s")) CALL("GetName", IN("i") OUT("s")) CALL("GetLocalizedName", IN("i") OUT("s"))
    CALL("GetKeyBinding", IN("i") OUT("s")) CALL("GetActions", OUT("a(sss)")) CALL("DoAction", IN("i") OUT("b"))
    "</interface><interface name='" A11Y "Text'>"
    HAS("CharacterCount", "i") HAS("CaretOffset", "i") CALL("GetStringAtOffset", IN("i") IN("u") PART("s")) CALL("GetText", IN("i") IN("i") OUT("s")) CALL("SetCaretOffset", IN("i") OUT("b"))
    CALL("GetTextBeforeOffset", IN("i") IN("u") PART("s")) CALL("GetTextAtOffset", IN("i") IN("u") PART("s")) CALL("GetTextAfterOffset", IN("i") IN("u") PART("s"))
    CALL("GetCharacterAtOffset", IN("i") OUT("i")) CALL("GetAttributeValue", IN("i") IN("s") OUT("s")) CALL("GetAttributes", IN("i") PART("a{ss}")) CALL("GetDefaultAttributes", OUT("a{ss}"))
    CALL("GetCharacterExtents", IN("i") IN("u") OUT("i") OUT("i") OUT("i") OUT("i")) CALL("GetOffsetAtPoint", IN("i") IN("i") IN("u") OUT("i")) CALL("GetNSelections", OUT("i"))
    CALL("GetSelection", IN("i") OUT("i") OUT("i")) CALL("AddSelection", IN("i") IN("i") OUT("b")) CALL("RemoveSelection", IN("i") OUT("b")) CALL("SetSelection", IN("i") IN("i") IN("i") OUT("b"))
    CALL("GetRangeExtents", IN("i") IN("i") IN("u") OUT("i") OUT("i") OUT("i") OUT("i")) CALL("GetBoundedRanges", IN("i") IN("i") IN("i") IN("i") IN("u") IN("u") IN("u") OUT("a(iisv)"))
    CALL("GetAttributeRun", IN("i") IN("b") PART("a{ss}")) CALL("GetDefaultAttributeSet", OUT("a{ss}")) CALL("ScrollSubstringTo", IN("i") IN("i") IN("u") OUT("b"))
    CALL("ScrollSubstringToPoint", IN("i") IN("i") IN("u") IN("i") IN("i") OUT("b"))
    "</interface><interface name='" A11Y "EditableText'>"
    CALL("SetTextContents", IN("s") OUT("b")) CALL("InsertText", IN("i") IN("s") IN("i") OUT("b")) CALL("CopyText", IN("i") IN("i")) CALL("CutText", IN("i") IN("i") OUT("b"))
    CALL("DeleteText", IN("i") IN("i") OUT("b")) CALL("PasteText", IN("i") OUT("b"))
    "</interface><interface name='" A11Y "Selection'>"
    HAS("NSelectedChildren", "i") CALL("GetSelectedChild", IN("i") OUT("(so)")) CALL("SelectChild", IN("i") OUT("b")) CALL("DeselectSelectedChild", IN("i") OUT("b"))
    CALL("IsChildSelected", IN("i") OUT("b")) CALL("SelectAll", OUT("b")) CALL("ClearSelection", OUT("b")) CALL("DeselectChild", IN("i") OUT("b"))
    "</interface><interface name='" A11Y "Value'>"
    HAS("MinimumValue", "d") HAS("MaximumValue", "d") HAS("MinimumIncrement", "d") HAS("Text", "s") "<property name='CurrentValue' type='d' access='readwrite'/>"
    "</interface><interface name='" A11Y "Cache'>" CALL("GetItems", OUT("a((so)(so)(so)iiassusau)"))
    "<signal name='AddAccessible'><arg type='((so)(so)(so)iiassusau)'/></signal><signal name='RemoveAccessible'><arg type='(so)'/></signal></interface></node>";
#undef IN
#undef OUT
#undef CALL
#undef HAS
#undef PART
static void at_load(void) {
    if (at_cache_info) return;
#define DS_INTO at_g
#define DS_FILE "libglib-2.0.so.0"
#define DS_PACKAGE "libglib2.0-0"
    void* lib = ds_library(DS_FILE, DS_PACKAGE);
    AT_GLIB(DS_LOAD)
#undef DS_FILE
#define DS_FILE "libgio-2.0.so.0"
    lib = ds_library(DS_FILE, DS_PACKAGE);
    AT_GIO(DS_LOAD)
#undef DS_FILE
#define DS_FILE "libgobject-2.0.so.0"
    lib = ds_library(DS_FILE, DS_PACKAGE);
    AT_GOBJECT(DS_LOAD)
#undef DS_FILE
#undef DS_PACKAGE
#undef DS_INTO
    static void* all;                           /* stays as long as the program */
    all = at_g.g_dbus_node_info_new_for_xml(at_xml, NULL);
    for (int i = 0; i < IF_COUNT; i++) at_infos[i] = at_g.g_dbus_node_info_lookup_interface(all, at_names[i]);
    at_cache_info = at_g.g_dbus_node_info_lookup_interface(all, A11Y "Cache");
}

/* ---- Texts. Others count signs, and we have bytes. */
static int64_t at_chars(const char* s, size_t bytes) {
    int64_t n = 0;
    for (size_t i = 0; i < bytes && s[i]; i++) n += ((unsigned char)s[i] & 0xC0) != 0x80;
    return n;
}
static int64_t at_length(const char* s) { return at_chars(s, SIZE_MAX); }
/* Where a sign begins, or the end. */
static size_t at_byte(const char* s, int64_t chars) {
    size_t i = 0;
    while (s[i] && chars > 0) { i++; while (((unsigned char)s[i] & 0xC0) == 0x80) i++; chars--; }
    return i;
}
static uint32_t at_sign(const char* p) {
    const unsigned char* s = (const unsigned char*)p;
    if (s[0] < 0x80) return s[0];
    if (s[0] < 0xE0) return (uint32_t)(s[0] & 31) << 6 | (s[1] & 63);
    if (s[0] < 0xF0) return (uint32_t)(s[0] & 15) << 12 | (uint32_t)(s[1] & 63) << 6 | (s[2] & 63);
    return (uint32_t)(s[0] & 7) << 18 | (uint32_t)(s[1] & 63) << 12 | (uint32_t)(s[2] & 63) << 6 | (s[3] & 63);
}
/* D-Bus takes nothing that is not UTF-8. */
static void at_clean(char** s) {
    if (!*s || at_g.g_utf8_validate(*s, -1, NULL)) return;
    char* valid = at_g.g_utf8_make_valid(*s, -1);
    free(*s);
    *s = strdup(valid);
    ds_g.g_free(valid);
    if (!*s) abort();
}
/* The part of a text around a sign, both ends in signs. A line ends where the text says so: where it is broken to fit, `at_line` asks
   the program. A word or a sentence goes on to where the next one begins. */
enum { BY_CHAR, BY_WORD, BY_SENTENCE, BY_LINE, BY_PARAGRAPH };
static void at_part(const char* s, int64_t offset, int by, int64_t out[2]) {
    int64_t length = at_length(s);
    offset = offset < 0 ? 0 : offset > length ? length : offset;
    out[0] = out[1] = offset;
    if (by == BY_CHAR) { out[1] = offset < length ? offset + 1 : offset; return; }
    size_t at = at_byte(s, offset), from = at, to = at;
    while (from && s[from - 1] != '\n') from--;
    while (s[to] && s[to] != '\n') to++;
    int64_t first = offset - at_chars(s + from, at - from), n = at_chars(s + from, to - from);
    out[0] = first;
    out[1] = first + n + (s[to] == '\n');
    if (by >= BY_LINE || !n) return;
    pg_attr* a = calloc((size_t)n + 1, sizeof *a);
    if (!a) abort();
    pg.pango_get_log_attrs(s + from, (int)(to - from), -1, pg_language, a, (int)n + 1);
    unsigned int begins = by == BY_WORD ? 1 : 8;    /* of the bits from the sixth on */
    int64_t i = offset - first, k = i + 1;
    while (i > 0 && !(i < n && a[i].others & begins)) i--;
    while (k < n && !(a[k].others & begins)) k++;
    out[0] = first + i;
    if (k < n) out[1] = first + k;
    free(a);
}

/* ---- The tree. */
enum { WHAT_APP = 1, WHAT_WINDOW, WHAT_BAR, WHAT_ENTRY, WHAT_MENU, WHAT_LINE, WHAT_ASK, WHAT_ANSWER, WHAT_ITEM, WHAT_BUTTON };
enum { ROLE_CHECK_BOX = 7, ROLE_COMBO_BOX = 11, ROLE_DIALOG = 16, ROLE_FRAME = 23, ROLE_IMAGE = 27, ROLE_LABEL = 29, ROLE_LIST = 31, ROLE_MENU = 33, ROLE_MENU_BAR, ROLE_MENU_ITEM, ROLE_TAB = 37, ROLE_TABS, ROLE_PANEL = 39, ROLE_PROGRESS = 42,
       ROLE_BUTTON = 43, ROLE_SCROLL_PANE = 49, ROLE_SEPARATOR = 50, ROLE_SLIDER = 51, ROLE_TEXT = 61, ROLE_APPLICATION = 75, ROLE_ENTRY = 79 };
enum { ST_ACTIVE = 1, ST_BUSY = 3, ST_CHECKED = 4, ST_EDITABLE = 7, ST_ENABLED, ST_EXPANDABLE, ST_EXPANDED, ST_FOCUSABLE, ST_FOCUSED, ST_HORIZONTAL = 14, ST_MODAL = 16, ST_MULTI_LINE, ST_RESIZABLE = 21, ST_SELECTABLE, ST_SELECTED, ST_SENSITIVE,
       ST_SHOWING, ST_SINGLE_LINE, ST_VERTICAL = 29, ST_VISIBLE, ST_SELECTABLE_TEXT = 38, ST_CHECKABLE = 41, ST_HAS_POPUP };
#define ST(s) (UINT64_C(1) << ST_##s)
/* Those that can change while a node is there. The focus and the active window are told apart from these. */
static const struct { int state; const char* name; } at_states[] = {
    { ST_BUSY, "busy" },
    { ST_CHECKED, "checked" }, { ST_EDITABLE, "editable" }, { ST_ENABLED, "enabled" }, { ST_EXPANDED, "expanded" }, { ST_FOCUSABLE, "focusable" }, { ST_SELECTED, "selected" }, { ST_SENSITIVE, "sensitive" }, { ST_SHOWING, "showing" },
};
typedef struct {
    int64_t id;                                 /* what its path says: of an item its `ident`, of others less than 0 */
    int what, role;
    int around, first, last, next, count, at;   /* nodes by their place in the tree, or -1; how many are in it, and which one it is */
    int other;                                  /* the same node in the tree before or after this one, or -1 */
    int part;                                   /* in which window, by its place in `parts` */
    int of;                                     /* which item, entry, line or button */
    bool is_moved;
    uint64_t states;
    double box[4], seen[4];                     /* place and size, and two corners of what can be seen; in points, from where the program begins */
    const char *name, *text, *hint;             /* `text` is NULL for what has none */
    int64_t from, to, caret;                    /* what is selected in the text, in signs, and which end of that moves */
} at_node;
/* A window. */
typedef struct {
    int64_t number;
    int node;                                   /* or -1 if it is gone meanwhile */
    ds_items items;
    bool shares_items;                          /* a panel-only snapshot borrows these from its successor until the diff is sent */
    double w, h;
    char* title, *ask[4];
    int64_t asked;                              /* the number of the question */
} at_window;
typedef struct {
    at_node* all;
    size_t count, room, slot_count;
    int* slots;                                 /* finds a node by its number */
    at_window* parts;
    size_t part_count, part_room;
    int active;                                 /* the window that has the keys, or -1 */
    ds_entries bar, menu;
    double opened_at;                           /* when the menu came */
    int focus, selected_in, selected;           /* the node with the focus or -1, and the line that is chosen in a menu that is open */
} at_tree;
static at_tree at_trees[2];
static at_tree* at_now = &at_trees[0];
static ds_items at_spare;                       /* room for the items of a later frame */
static void* at_bus, *at_context;
static char at_name[64], at_desktop_name[64], at_desktop[256];
static int at_app_id;
static atomic_bool at_is_on, at_is_called, at_has_panels;       /* there is a bus; `at_take` will come; menus or questions are new */
static atomic_bool at_wants_keys;               /* somebody listens to the keys, and answers in time */
static int64_t at_serial;                       /* how many trees there were */
static bool at_has_wanted;                      /* something was asked of the program, so what is here may be old */

/* A number for what is no item. `serial` tells apart the menus and questions that come one after the other. */
static int64_t at_own(int what, int64_t serial, int64_t i) { return -(what | (serial & 0xFFFFFFF) << 4 | i << 32); }
static int at_find(const at_tree* t, int64_t id) {
    if (!t->slot_count) return -1;
    for (size_t k = (size_t)((uint64_t)id * UINT64_C(0x9E3779B97F4A7C15) >> 20) & (t->slot_count - 1);; k = (k + 1) & (t->slot_count - 1)) {
        if (t->slots[k] < 0 || t->all[t->slots[k]].id == id) return t->slots[k];
    }
}
static void at_index(at_tree* t) {
    size_t want = 64;
    while (want < t->count * 2) want *= 2;
    if (want != t->slot_count) { free(t->slots); t->slots = malloc((t->slot_count = want) * sizeof *t->slots); }
    if (!t->slots) abort();
    memset(t->slots, 0xFF, want * sizeof *t->slots);
    for (size_t i = 0; i < t->count; i++) {
        size_t k = (size_t)((uint64_t)t->all[i].id * UINT64_C(0x9E3779B97F4A7C15) >> 20) & (want - 1);
        while (t->slots[k] >= 0) k = (k + 1) & (want - 1);
        t->slots[k] = (int)i;
    }
}
static int at_add(at_tree* t, int around, at_node n) {
    t->all = kw_grown(t->all, t->count, &t->room, sizeof *t->all);
    int i = (int)t->count++;
    n.around = around;
    n.part = (int)t->part_count - 1;
    n.first = n.last = n.next = n.other = -1;
    if (!n.name) n.name = "";
    if (!n.hint) n.hint = "";
    if (around >= 0) {
        at_node* p = &t->all[around];
        n.at = p->count++;
        if (p->last < 0) p->first = i; else t->all[p->last].next = i;
        p->last = i;
        /* What a `scroll` cuts off cannot be seen, nor what is in there. */
        bool cuts = p->role == ROLE_SCROLL_PANE || p->role == ROLE_LIST || p->what == WHAT_WINDOW;
        memcpy(n.seen, p->seen, sizeof n.seen);
        if (cuts) for (int k = 0; k < 2; k++) { n.seen[k] = fmax(p->seen[k], p->box[k]); n.seen[k + 2] = fmin(p->seen[k + 2], p->box[k] + p->box[k + 2]); }
    }
    n.states |= ST(VISIBLE);
    t->all[i] = n;
    return i;
}
static bool at_can_be_seen(const at_node* n) {
    return fmax(n->seen[0], n->box[0]) < fmin(n->seen[2], n->box[0] + n->box[2]) && fmax(n->seen[1], n->box[1]) < fmin(n->seen[3], n->box[1] + n->box[3]);
}
static void at_forget(at_tree* t) {
    t->count = 0;
    t->focus = t->selected = t->selected_in = t->active = -1;
    for (size_t k = 0; k < t->part_count; k++) {
        at_window* p = &t->parts[k];
        if (!p->shares_items) {
            ds_forget_items(&p->items);
            if (p->items.room > at_spare.room) { ds_items was = at_spare; at_spare = p->items; p->items = was; }
            free(p->items.all);
        }
        free(p->title);
        for (int i = 0; i < 4; i++) free(p->ask[i]);
        *p = (at_window){ 0 };
    }
    t->part_count = 0;
    ds_forget(&t->bar);
    ds_forget(&t->menu);
}

static const ds_item* at_item(const at_tree* t, const at_node* n) { return n->what == WHAT_ITEM ? &t->parts[n->part].items.all[n->of] : NULL; }
/* The window that is added now is the last one. */
static at_window* at_last(const at_tree* t) { return &t->parts[t->part_count - 1]; }
static bool at_is_typed_in(const at_node* n) { return n->role == ROLE_ENTRY || n->role == ROLE_TEXT; }
/* Whether the program can be asked for places in its text, which is as it is shown. */
static bool at_has_places(const at_tree* t, const at_node* n) { const ds_item* i = at_item(t, n); return i && (i->has_words || at_is_typed_in(n)); }
static bool at_can_press(const at_node* n) {
    return n->states & ST(ENABLED) && (n->role == ROLE_BUTTON || n->role == ROLE_CHECK_BOX || n->role == ROLE_COMBO_BOX || n->role == ROLE_TAB || n->what == WHAT_LINE || n->what == WHAT_ENTRY);
}

static void at_mark(at_node* n, int64_t anchor, int64_t caret) {
    n->from = at_chars(n->text, (size_t)(anchor < caret ? anchor : caret));
    n->to = at_chars(n->text, (size_t)(anchor < caret ? caret : anchor));
    n->caret = anchor < caret ? n->to : n->from;
}
static void at_add_items(at_tree* t) {
    int base = (int)t->count;
    const ds_items* items = &at_last(t)->items;
    for (size_t k = 0; k < items->count; k++) {
        const ds_item* i = &items->all[k];
        at_node n = { .id = i->ident, .what = WHAT_ITEM, .of = (int)k, .box = { i->x, i->y, i->w, i->h }, .name = i->texts[0], .hint = i->texts[2] };
        bool is_control = true, is_text = false;
        switch (i->kind) {
        case IT_BUTTON: n.role = ROLE_BUTTON; break;
        case IT_CHECKBOX: n.role = ROLE_CHECK_BOX; n.states = ST(CHECKABLE); break;
        case IT_SELECT: n.role = ROLE_COMBO_BOX; n.states = ST(HAS_POPUP) | ST(EXPANDABLE); break;
        case IT_INPUT: n.role = ROLE_ENTRY; n.states = ST(SINGLE_LINE); is_text = true; break;
        case IT_AREA: n.role = ROLE_TEXT; n.states = ST(MULTI_LINE); is_text = true; break;
        case IT_SLIDER: n.role = ROLE_SLIDER; n.states = i->is_upright ? ST(VERTICAL) : ST(HORIZONTAL); break;
        case IT_TAB: n.role = ROLE_TAB; n.states = ST(SELECTABLE) | (i->checked ? ST(SELECTED) : 0); break;
        case IT_PROGRESS: n.role = ROLE_PROGRESS; n.states = (i->is_upright ? ST(VERTICAL) : ST(HORIZONTAL)) | (i->has_range ? 0 : ST(BUSY)); is_control = false; break;
        case IT_TABS: n.role = ROLE_TABS; is_control = false; break;
        default:
            is_control = false;
            n.role = i->kind == IT_TEXT ? ROLE_LABEL : i->kind == IT_SCROLL ? ROLE_SCROLL_PANE : i->kind == IT_LIST ? ROLE_LIST : i->kind == IT_IMAGE ? ROLE_IMAGE : ROLE_PANEL;
        }
        if (is_text || n.role == ROLE_COMBO_BOX) n.text = i->texts[1] ? i->texts[1] : "";
        if (n.role == ROLE_LABEL) n.text = n.name ? n.name : "";
        if (!i->disabled) n.states |= ST(ENABLED) | ST(SENSITIVE) | (is_control ? ST(FOCUSABLE) : 0) | (is_text ? ST(EDITABLE) : 0);
        if (is_text || i->can_select) n.states |= ST(SELECTABLE_TEXT);
        if (i->anchor != i->caret && n.text) at_mark(&n, i->anchor, i->caret);
        if (is_text && i->focused) at_mark(&n, items->anchor, items->caret);
        if (i->checked && i->kind != IT_TAB) n.states |= ST(CHECKED);
        int at = at_add(t, i->around < 0 ? at_last(t)->node : base + (int)i->around, n);
        if (at_can_be_seen(&t->all[at])) t->all[at].states |= ST(SHOWING);
        if (i->focused) t->focus = at;
    }
}

/* A line of a menu, or a title of the bar. */
static int at_add_entry(at_tree* t, int around, int64_t id, int what, int i, const ds_entry* e) {
    at_node n = { .id = id, .what = what, .of = i, .name = e->title, .role = e->kind == IT_SEPARATOR ? ROLE_SEPARATOR : e->kind == IT_MENU ? ROLE_MENU : ROLE_MENU_ITEM };
    if (e->kind == IT_SEPARATOR) return at_add(t, around, n);
    n.states = ST(FOCUSABLE) | ST(SELECTABLE) | (e->disabled ? 0 : ST(ENABLED) | ST(SENSITIVE));
    if (e->checked) n.states |= ST(CHECKED) | ST(CHECKABLE);
    return at_add(t, around, n);
}
static void at_copy_entries(ds_entries* to, const ds_entries* from) {
    for (size_t i = 0; i < from->count; i++) {
        ds_entry e = from->all[i];
        e.disabled = ds_is_off(&e);
        at_clean(&ds_add_entry(to, e, e.title, strlen(e.title))->title);
    }
}
/* Places what is open, whose entries begin at node `base`, and gives the focus to the line that is lit. */
static void at_place_levels(at_tree* t, int base, int menu) {
    for (int k = 0; k < ds_level_count; k++) {
        const ds_level* l = &ds_levels[k];
        int in = l->around < 0 ? menu : base + (int)l->around;
        if (in < 0) continue;
        t->all[in].states |= ST(EXPANDED);
        for (int row = 0; row < l->count; row++) {
            at_node* n = &t->all[base + l->rows[row]];
            double top = ds_row_top(l, row) - l->from;
            memcpy(n->box, (double[4]){ l->x, l->y + top, l->w, ds_row_height(&ds_menu.all[l->rows[row]]) }, sizeof n->box);
            if (top + n->box[3] > 0 && top < l->seen) n->states |= ST(SHOWING);
            if (row == l->hover) { n->states |= ST(SELECTED); t->focus = t->selected = base + l->rows[row]; t->selected_in = in; }
        }
    }
}
/* The dropdown that this menu is of. */
static int at_owner(const at_tree* t, double x, double y) {
    if (t->focus >= 0 && t->all[t->focus].role == ROLE_COMBO_BOX) return t->focus;
    for (size_t i = (size_t)at_last(t)->node + 1; i < t->count; i++) {
        const at_node* n = &t->all[i];
        if (n->role == ROLE_COMBO_BOX && x >= n->box[0] && x < n->box[0] + n->box[2] && y >= n->box[1] && y < n->box[1] + n->box[3]) return (int)i;
    }
    return at_last(t)->node;
}
static void at_add_menu(at_tree* t) {
    static double last;
    static int64_t serial;
    if (last != ds_opened_at) { last = ds_opened_at; serial++; }
    t->opened_at = ds_opened_at;
    const ds_level* l = &ds_levels[0];
    at_copy_entries(&t->menu, &ds_menu);
    int window = at_last(t)->node, around = ds_menu_is_select ? at_owner(t, ds_menu_x, ds_menu_y) : window;
    int menu = at_add(t, around, (at_node){ .id = at_own(WHAT_MENU, serial, 0), .what = WHAT_MENU, .role = ROLE_MENU, .states = ST(ENABLED) | ST(SENSITIVE) | ST(SHOWING) | ST(FOCUSABLE), .box = { l->x, l->y, l->w, l->seen } });
    if (around != window) t->all[around].states |= ST(EXPANDED);
    int base = (int)t->count;
    for (size_t i = 0; i < t->menu.count; i++) {
        const ds_entry* e = &t->menu.all[i];
        at_add_entry(t, e->around < 0 || e->around >= (int64_t)i ? menu : base + (int)e->around, at_own(WHAT_LINE, serial, (int64_t)i), WHAT_LINE, (int)i, e);
        /* In a dropdown one of them is chosen before any is lit. */
        if (ds_menu_is_select && e->checked) { t->selected = base + (int)i; t->selected_in = menu; }
    }
    t->focus = menu;
    at_place_levels(t, base, menu);
    if (t->selected >= 0) t->all[t->selected].states |= ST(SELECTED);
}
/* Gives where its entries begin. */
static int at_add_bar(at_tree* t) {
    const ds_panel* p = &ds_own()->panels[PN_TOP];
    double top = p->y + ds_bar_top(), high = p->h - ds_bar_top();
    int bar = at_add(t, at_last(t)->node, (at_node){ .id = at_own(WHAT_BAR, 0, 0), .what = WHAT_BAR, .role = ROLE_MENU_BAR, .states = ST(ENABLED) | ST(SENSITIVE) | ST(SHOWING), .box = { p->x, top, p->w, high } });
    int base = (int)t->count;
    at_copy_entries(&t->bar, &ds_bar);
    for (size_t i = 0; i < t->bar.count; i++) {
        const ds_entry* e = &t->bar.all[i];
        int n = at_add_entry(t, e->around < 0 || e->around >= (int64_t)i ? bar : base + (int)e->around, at_own(WHAT_ENTRY, 0, (int64_t)i), WHAT_ENTRY, (int)i, e);
        if (e->around < 0) {
            t->all[n].states |= ST(SHOWING);
            memcpy(t->all[n].box, (double[4]){ p->x + ds_bar_x((int64_t)i), top, e->wide + 20, high }, sizeof t->all[n].box);
        }
    }
    return base;
}
static void at_add_question(at_tree* t) {
    at_window* w = at_last(t);
    const ds_ask* a = ds_own()->asked;
    const ds_panel* p = &ds_own()->panels[PN_ASK];
    for (int i = 0; i < 4; i++) { if (!(w->ask[i] = strdup(a->parts[i]))) abort(); at_clean(&w->ask[i]); }
    w->asked = a->number;
    double x = p->x + ASK_EDGE, y = p->y + ASK_EDGE;
    uint64_t is_there = ST(ENABLED) | ST(SENSITIVE) | ST(SHOWING);
    int box = at_add(t, w->node, (at_node){ .id = at_own(WHAT_ASK, a->number, 0), .what = WHAT_ASK, .role = ROLE_DIALOG, .name = w->ask[0], .states = is_there | ST(MODAL) | ST(ACTIVE), .box = { x, y, ASK_WIDE, ds_ask_high(a) } });
    if (w->ask[1][0]) at_add(t, box, (at_node){ .id = at_own(WHAT_ANSWER, a->number, 3), .what = WHAT_ANSWER, .role = ROLE_LABEL, .name = w->ask[1], .text = w->ask[1], .states = is_there, .box = { x + ASK_PAD, y + ASK_PAD + a->title_high + 10, ASK_WIDE - 2 * ASK_PAD, a->text_high } });
    for (int i = 1; i <= 2; i++) {
        const char* s = w->ask[i == 2 ? 2 : 3];
        double b[4];
        if (!*s && i == 1) continue;
        ds_ask_button(a, i, b);
        int n = at_add(t, box, (at_node){ .id = at_own(WHAT_ANSWER, a->number, i), .what = WHAT_ANSWER, .of = i, .role = ROLE_BUTTON, .name = s, .states = is_there | ST(FOCUSABLE), .box = { p->x + b[0], p->y + b[1], b[2], b[3] } });
        if (a->is_yes == (i == 2)) t->focus = n;
    }
}

/* The buttons of the window that we draw. */
static void at_add_buttons(at_tree* t) {
    const ds_panel* p = &ds_own()->panels[PN_TOP];
    const char* const sides[] = { ds_own()->left, ds_own()->right };
    for (int k = 0; k < 2; k++) for (const char* s = sides[k]; *s; s++) {
        const char* name = *s == 'x' ? "Close" : *s == 'm' ? "Minimize" : ds_own()->top.is_large ? "Restore" : "Maximize";
        at_add(t, at_last(t)->node, (at_node){ .id = at_own(WHAT_BUTTON, kw_on->number, *s), .what = WHAT_BUTTON, .of = *s, .role = ROLE_BUTTON, .name = name, .states = ST(ENABLED) | ST(SENSITIVE) | ST(SHOWING), .box = { p->x + ds_button_at(*s), p->y + ds_button_top(), BUTTON, BUTTON } });
    }
}

/* ---- What the others are told. */
static const char* at_path(int64_t id, char out[96]) {
    if (id >= 0) snprintf(out, 96, "/org/a11y/atspi/accessible/%lld", (long long)id);
    else if (id == at_own(WHAT_APP, 0, 0)) return "/org/a11y/atspi/accessible/root";
    else snprintf(out, 96, "/org/a11y/atspi/accessible/own%lld", -(long long)id);
    return out;
}
static bool at_id(const char* path, int64_t* id) {
    const char* s = strrchr(path, '/') + 1;
    char* end;
    if (!strcmp(s, "root")) { *id = at_own(WHAT_APP, 0, 0); return true; }
    bool is_own = !strncmp(s, "own", 3);
    if (is_own) s += 3;
    if (*s < '0' || *s > '9') return false;
    *id = strtoll(s, &end, 10);
    if (is_own) *id = -*id;
    return !*end;
}
static void* at_ref(const at_tree* t, int node) {
    char path[96];
    return node < 0 ? at_g.g_variant_new("(so)", "", "/org/a11y/atspi/null") : at_g.g_variant_new("(so)", at_name, at_path(t->all[node].id, path));
}
static int at_interfaces(const at_tree* t, const at_node* n) {
    if (n->what == WHAT_APP) return IF_ACCESSIBLE | IF_APPLICATION;
    int all = IF_ACCESSIBLE | IF_COMPONENT;
    const ds_item* i = at_item(t, n);
    if (i && i->has_range) all |= IF_VALUE;
    if (n->role == ROLE_BUTTON || n->role == ROLE_CHECK_BOX || n->role == ROLE_COMBO_BOX || n->role == ROLE_TAB || n->role == ROLE_MENU_ITEM || (n->role == ROLE_MENU && n->what != WHAT_MENU) || (i && i->has_menu)) all |= IF_ACTION;
    if (n->text) all |= IF_TEXT;
    if (at_is_typed_in(n)) all |= IF_EDITABLE;
    if (n->what == WHAT_MENU) all |= IF_SELECTION;
    return all;
}
/* What it says after its name. */
static const char* at_tip(const at_tree* t, const at_node* n) { const ds_item* i = at_item(t, n); return i && i->texts[3] ? i->texts[3] : ""; }
/* Everything about a node at once, for those who keep it. */
static void* at_summary(const at_tree* t, int i) {
    const at_node* n = &t->all[i];
    void* names = at_g.g_variant_builder_new("as"), *states = at_g.g_variant_builder_new("au");
    for (int k = 0; k < IF_COUNT; k++) if (at_interfaces(t, n) >> k & 1) at_g.g_variant_builder_add(names, "s", at_names[k]);
    at_g.g_variant_builder_add(states, "u", (uint32_t)n->states);
    at_g.g_variant_builder_add(states, "u", (uint32_t)(n->states >> 32));
    void* around = i ? at_ref(t, n->around) : at_g.g_variant_new("(so)", at_desktop_name, at_desktop);
    void* v = at_g.g_variant_new("(@(so)@(so)@(so)iiassusau)", at_ref(t, i), at_ref(t, 0), around, i ? n->at : -1, n->count, names, n->name, (uint32_t)n->role, at_tip(t, n), states);
    at_g.g_variant_builder_unref(names);
    at_g.g_variant_builder_unref(states);
    return v;
}
static void at_emit(int64_t id, const char* group, const char* what, const char* detail, int64_t a, int64_t b, void* any) {
    char path[96], interface[64];
    snprintf(interface, sizeof interface, A11Y "Event.%s", group);
    at_g.g_dbus_connection_emit_signal(at_bus, NULL, at_path(id, path), interface, what, at_g.g_variant_new("(siiva{sv})", detail, (int)a, (int)b, any ? any : at_g.g_variant_new("i", 0), NULL), NULL);
}
static void at_tell_state(int64_t id, const char* state, bool on) { at_emit(id, "Object", "StateChanged", state, on, 0, NULL); }
static void at_tell_child(const at_tree* t, int64_t around, bool is_new, int at, int child) { at_emit(around, "Object", "ChildrenChanged", is_new ? "add" : "remove", at, 0, at_ref(t, child)); }
static void at_tell_cache(const char* what, void* with) { at_g.g_dbus_connection_emit_signal(at_bus, NULL, "/org/a11y/atspi/cache", A11Y "Cache", what, with, NULL); }

/* Those who keep the tree change theirs with every one of these, so what is in a node is right after each. */
static void at_tell_children(at_tree* was, at_tree* is) {
    for (size_t i = 0; i < was->count; i++) was->all[i].other = at_find(is, was->all[i].id);
    for (size_t i = 0; i < was->count; i++) {
        at_node* n = &was->all[i];
        if (n->other >= 0) is->all[n->other].other = (int)i;
    }
    for (size_t i = 1; i < was->count; i++) {
        at_node* n = &was->all[i], *p = &was->all[n->around];
        if (n->other >= 0 && is->all[n->other].around == p->other) continue;
        n->is_moved = true;
        if (p->other >= 0) at_tell_child(was, p->id, false, n->at, (int)i);
        if (n->other >= 0) continue;
        if (n->what == WHAT_WINDOW) at_emit(n->id, "Window", "Destroy", "", 0, 0, NULL);
        at_tell_state(n->id, "defunct", true);
        at_tell_cache("RemoveAccessible", at_g.g_variant_new("(@(so))", at_ref(was, (int)i)));
    }
    for (size_t i = 1; i < is->count; i++) if (is->all[i].other < 0) at_tell_cache("AddAccessible", at_g.g_variant_new("(@((so)(so)(so)iiassusau))", at_summary(is, (int)i)));
    for (size_t i = 0; i < is->count; i++) {
        const at_node* p = &is->all[i];
        if (p->other < 0) continue;
        int next = was->all[p->other].first;        /* the one that others think is there */
        for (int c = p->first; c >= 0; c = is->all[c].next) {
            const at_node* n = &is->all[c];
            while (next >= 0 && was->all[next].is_moved) next = was->all[next].next;
            if (n->other >= 0 && n->other == next) { next = was->all[next].next; continue; }
            if (n->other >= 0 && !was->all[n->other].is_moved) { was->all[n->other].is_moved = true; at_tell_child(is, p->id, false, n->at, c); }
            at_tell_child(is, p->id, true, n->at, c);
            if (n->what == WHAT_WINDOW && n->other < 0) at_emit(n->id, "Window", "Create", "", 0, 0, NULL);
        }
    }
}
/* What is gone of a text, and what came for it. */
static void at_tell_text(int64_t id, const char* was, const char* is) {
    size_t a = strlen(was), b = strlen(is), head = 0, tail = 0;
    while (head < a && head < b && was[head] == is[head]) head++;
    while (head && ((unsigned char)was[head] & 0xC0) == 0x80) head--;
    while (head && ((unsigned char)is[head] & 0xC0) == 0x80) head--;
    while (tail < a - head && tail < b - head && was[a - 1 - tail] == is[b - 1 - tail]) tail++;
    while (tail && ((unsigned char)was[a - tail] & 0xC0) == 0x80) tail--;
    int64_t at = at_chars(is, head);
    for (int i = 0; i < 2; i++) {
        const char* s = i ? is : was;
        size_t n = (i ? b : a) - head - tail;
        if (!n) continue;
        char* part = strndup(s + head, n);
        if (!part) abort();
        at_emit(id, "Object", "TextChanged", i ? "insert" : "delete", at, at_chars(part, n), at_g.g_variant_new("s", part));
        free(part);
    }
}
static bool at_is_other(const char* a, const char* b) { return a != b && strcmp(a, b); }
static void at_tell_property(int64_t id, const char* what, void* v) { at_emit(id, "Object", "PropertyChange", what, 0, 0, v); }
static void at_tell(at_tree* was, at_tree* is) {
    at_tell_children(was, is);
    for (size_t i = 0; i < is->count; i++) {
        const at_node* n = &is->all[i], *o = n->other < 0 ? NULL : &was->all[n->other];
        if (!o) continue;
        if (n->role != o->role) at_tell_property(n->id, "accessible-role", at_g.g_variant_new("i", n->role));
        if (n->text && o->text && at_is_other(n->text, o->text)) {
            at_tell_text(n->id, o->text, n->text);
            if (n->role == ROLE_COMBO_BOX) at_tell_property(n->id, "accessible-value", at_g.g_variant_new("s", n->text));
        }
        if (at_is_other(n->name, o->name)) at_tell_property(n->id, "accessible-name", at_g.g_variant_new("s", n->name));
        if (at_is_other(at_tip(is, n), at_tip(was, o))) at_tell_property(n->id, "accessible-description", at_g.g_variant_new("s", at_tip(is, n)));
        const ds_item* i_is = at_item(is, n), *i_was = at_item(was, o);
        if (i_is && i_was && i_is->has_range && (i_is->now < i_was->now || i_is->now > i_was->now)) at_tell_property(n->id, "accessible-value", at_g.g_variant_new("d", i_is->now));
        for (size_t k = 0; n->states != o->states && k < sizeof at_states / sizeof *at_states; k++) {
            uint64_t bit = UINT64_C(1) << at_states[k].state;
            if ((n->states ^ o->states) & bit) at_tell_state(n->id, at_states[k].name, n->states & bit);
        }
    }
    if (is->selected != -1 && (was->selected < 0 || was->all[was->selected].other != is->selected)) at_emit(is->all[is->selected_in].id, "Object", "SelectionChanged", "", 0, 0, NULL);
    int left = was->active < 0 ? -1 : was->parts[was->active].node, window = is->active < 0 ? -1 : is->parts[is->active].node;
    int before = left < 0 ? -1 : was->focus, now = window < 0 ? -1 : is->focus, same = before < 0 ? -1 : was->all[before].other;
    bool is_other = left < 0 || window < 0 ? left != window : was->all[left].other != window;
    if (same >= 0 && same != now) at_tell_state(was->all[before].id, "focused", false);
    if (is_other && left >= 0 && was->all[left].other >= 0) { at_tell_state(was->all[left].id, "active", false); at_emit(was->all[left].id, "Window", "Deactivate", "", 0, 0, NULL); }
    if (is_other && window >= 0) { at_emit(is->all[window].id, "Window", "Activate", "", 0, 0, NULL); at_tell_state(is->all[window].id, "active", true); }
    if (now >= 0 && same != now) at_tell_state(is->all[now].id, "focused", true);
    for (size_t i = 0; i < is->count; i++) {
        const at_node* n = &is->all[i], *o = n->other < 0 ? NULL : &was->all[n->other];
        if (!o || (n->from == o->from && n->to == o->to && n->caret == o->caret)) continue;
        /* Who hears that a text has the focus now asks where the caret is. */
        if (at_is_typed_in(n) && ((int)i != now || same != now)) continue;
        if (n->caret != o->caret) at_emit(n->id, "Object", "TextCaretMoved", "", n->caret, 0, NULL);
        if ((n->from != n->to || o->from != o->to) && (n->from != o->from || n->to != o->to)) at_emit(n->id, "Object", "TextSelectionChanged", "", 0, 0, NULL);
    }
}
/* What is in the window `kw_on`, whose items are those of the last part. With `ds_lock`. */
static void at_add_window(at_tree* t) {
    at_window* p = at_last(t);
    double above = ds_above();
    bool is_active = ds_is_play ? ds_own()->is_front : ds_own()->top.is_active;
    p->title = strdup(ds_own()->title);
    at_clean(&p->title);
    p->node = at_add(t, 0, (at_node){ .id = at_own(WHAT_WINDOW, 0, kw_on->number), .what = WHAT_WINDOW, .role = ROLE_FRAME, .name = p->title, .states = ST(ENABLED) | ST(SENSITIVE) | ST(SHOWING) | (kw_on->how.can_resize ? ST(RESIZABLE) : 0), .box = { 0, -above, p->w, p->h + above } });
    int last = t->focus, bar = ds_has_bar() ? at_add_bar(t) : -1;
    t->focus = -1;
    at_add_items(t);
    if (ds_has_buttons()) at_add_buttons(t);
    if (ds_level_count && ds_menu_of == kw_on) {
        if (ds_bar_open >= 0 && bar >= 0) { t->focus = bar + (int)ds_bar_open; at_place_levels(t, bar, -1); }
        else at_add_menu(t);
    }
    if (ds_own()->asked) at_add_question(t);
    /* One that is new is active before the other one has heard that it is not any more. */
    if (is_active) t->active = (int)t->part_count - 1; else t->focus = last;
}
/* If there is something new, makes a tree of it and tells the others. */
static void at_take(void) {
    bool has_panels = atomic_exchange(&at_has_panels, false), has_items = false;
    at_tree* old = at_now, *t = old == at_trees ? at_trees + 1 : at_trees;
    pthread_mutex_lock(&kw_lock);
    for (size_t i = 0; i < ds_all_count; i++) has_items |= ds_all[i]->has_fresh_items;
    for (size_t i = 0; (has_items || has_panels) && i < ds_all_count; i++) {
        sys_window* o = ds_all[i];
        at_window p = { .number = o->of->number, .node = -1, .w = o->of->w, .h = o->of->h };
        if (o->has_fresh_items) { p.items = o->items; o->items = at_spare; at_spare = (ds_items){ 0 }; }
        else for (size_t k = 0; k < old->part_count; k++) if (old->parts[k].number == p.number) {
            p.items = old->parts[k].items;
            old->parts[k].shares_items = true;
            break;
        }
        t->parts = kw_grown(t->parts, i, &t->part_room, sizeof *t->parts);
        t->parts[i] = p;
        o->has_fresh_items = false;
    }
    size_t count = has_items || has_panels ? ds_all_count : 0;
    pthread_mutex_unlock(&kw_lock);
    if (!count) return;
    for (size_t p = 0; p < count; p++) for (size_t i = 0; i < t->parts[p].items.count; i++) for (int k = 0; k < 4; k++) at_clean(&t->parts[p].items.all[i].texts[k]);
    t->focus = t->selected = t->selected_in = t->active = -1;
    t->part_count = 0;
    pthread_mutex_lock(&ds_lock);
    at_add(t, -1, (at_node){ .id = at_own(WHAT_APP, 0, 0), .what = WHAT_APP, .role = ROLE_APPLICATION, .name = program_invocation_short_name, .states = ST(ENABLED) | ST(SENSITIVE) | ST(SHOWING), .seen = { -1e6, -1e6, 1e6, 1e6 } });
    for (size_t p = 0; p < count; p++) {
        t->part_count++;
        sys_window* o = ds_of(t->parts[p].number);
        if (!o) continue;
        kw_on = o->of;
        at_add_window(t);
    }
    kw_on = &kw_first;
    pthread_mutex_unlock(&ds_lock);
    if (t->active >= 0) t->all[t->parts[t->active].node].states |= ST(ACTIVE);
    if (t->active >= 0 && t->focus >= 0) t->all[t->focus].states |= ST(FOCUSED);
    at_index(t);
    at_serial++;
    at_now = t;
    if (old->count) at_tell(old, t);
    at_forget(old);
}
static int at_take_soon(void* of) { (void)of; atomic_store(&at_is_called, false); if (atomic_load(&at_is_on)) at_take(); return 0; }
/* From any thread, also with locks: there are new items. */
static void at_items_are_new(void) {
    if (atomic_load(&at_is_on) && !atomic_exchange(&at_is_called, true)) ds_g.g_main_context_invoke(at_context, at_take_soon, NULL);
}
/* The same for menus and questions, but nobody waits for them when there is no reader. */
static void at_panels_are_new(void) {
    if (!atomic_load(&at_is_on)) return;
    atomic_store(&at_has_panels, true);
    if (kw_is_read()) at_items_are_new();
}
/* Before every answer. */
static void at_look(void) { ds_look_again(at_has_wanted); at_has_wanted = false; at_take(); }

/* ---- What others do. */
static void at_want(const at_node* n, int what, const char* text, int64_t from, int64_t to) {
    ds_want(at_now->parts[n->part].number, at_item(at_now, n), what, text, from, to);
    at_has_wanted = true;
}
/* What is not the program's is done by the main thread, if it is still there. */
typedef struct { int what, i; int64_t window, number; double opened_at; bool only_lights; } at_act;
static void at_act_now(void* of) {
    at_act* a = of;
    sys_window* o = ds_of(a->window);
    if (!o) { free(a); return; }
    kw_on = o->of;
    pthread_mutex_lock(&ds_lock);
    if (a->what == WHAT_ANSWER && ds_own()->asked && ds_own()->asked->number == a->number) ds_answer_ask(a->i == 2);
    if (a->what == WHAT_BUTTON && ds_has_buttons()) ds_press_button(a->i);
    if (a->what == WHAT_ENTRY && a->i < (int)ds_bar.count) {
        const ds_entry* e = &ds_bar.all[a->i];
        if (e->kind != IT_MENU) { if (!ds_is_off(e)) ds_choose(e, true); ds_close_menu(); }
        else if (e->around < 0) ds_open_bar(a->i, true);
    }
    if (a->what == WHAT_LINE && ds_has_menu && ds_menu_of == kw_on && ds_opened_at == a->opened_at) {
        for (int k = 0; k < ds_level_count; k++) for (int row = 0; row < ds_levels[k].count; row++) {
            if (ds_levels[k].rows[row] != a->i || !ds_can_light(&ds_menu.all[a->i])) continue;
            ds_light(k, row);
            if (!a->only_lights) ds_choose_row(k);
            k = MOST_LEVELS;
            break;
        }
    }
    pthread_mutex_unlock(&ds_lock);
    free(a);
}
static bool at_act_soon(const at_node* n, bool only_lights) {
    at_act* a = malloc(sizeof *a);
    if (!a) abort();
    const at_window* p = &at_now->parts[n->part];
    *a = (at_act){ n->what, n->of, p->number, p->asked, at_now->opened_at, only_lights };
    ds_do(at_act_now, a);
    return true;
}

/* A box for others: of the screen, of the window or of what is around it. Only some systems know where the window is; then lengths are
   pixels of the screen, and else points. */
static void at_box(const at_node* n, const double box[4], uint32_t of, int out[4]) {
    double x = 0, y = 0, by = 1;
    bool is_known = false;
    const at_window* w = &at_now->parts[n->part];
    if (ds->place) {
        pthread_mutex_lock(&ds_lock);
        sys_window* o = ds_of(w->number);
        if (o) { kw_on = o->of; is_known = ds->place(&x, &y); by = kw_scale_now(); }
        kw_on = &kw_first;
        pthread_mutex_unlock(&ds_lock);
    }
    double left = box[0], top = box[1];
    const at_node* p = of == 2 ? n->around > 0 ? &at_now->all[n->around] : NULL : &at_now->all[w->node];
    if (p && (of || !is_known)) { left -= p->box[0]; top -= p->box[1]; x = y = 0; }
    out[0] = (int)lround(x + left * by);
    out[1] = (int)lround(y + top * by);
    out[2] = (int)lround(box[2] * by);
    out[3] = (int)lround(box[3] * by);
}
/* The other way round: a place that they give for a node, in points of the program. */
static void at_point(const at_node* n, int a, int b, uint32_t of, double out[2]) {
    int box[4], more[4];
    /* How many of theirs a point has. */
    at_box(n, (double[4]){ 0, 0, 1000, 0 }, of, more);
    double by = more[2] / 1000.0;
    at_box(n, n->box, of, box);
    out[0] = n->box[0] + (a - box[0]) / by;
    out[1] = n->box[1] + (b - box[1]) / by;
}
/* The innermost node at a place, in points of the program. The last one is on top. */
static int at_under(int node, double x, double y) {
    const at_node* n = &at_now->all[node];
    bool is_in = x >= n->box[0] && x < n->box[0] + n->box[2] && y >= n->box[1] && y < n->box[1] + n->box[3];
    int found = -1;
    if (is_in || (n->role != ROLE_SCROLL_PANE && n->role != ROLE_LIST)) for (int c = n->first; c >= 0; c = at_now->all[c].next) { int k = at_under(c, x, y); if (k >= 0) found = k; }
    return found >= 0 ? found : is_in && n->states & ST(SHOWING) ? node : -1;
}

static const char* at_locale(void) {
    static const char* const names[] = { "LC_ALL", "LC_MESSAGES", "LANG" };
    for (int i = 0; i < 3; i++) { const char* s = getenv(names[i]); if (s && *s) return s; }
    return "C";
}
static const char* at_role_name(int role) {
    switch (role) {
    case ROLE_CHECK_BOX: return "check box";
    case ROLE_COMBO_BOX: return "combo box";
    case ROLE_DIALOG: return "dialog";
    case ROLE_FRAME: return "frame";
    case ROLE_IMAGE: return "image";
    case ROLE_LABEL: return "label";
    case ROLE_LIST: return "list";
    case ROLE_MENU: return "menu";
    case ROLE_MENU_BAR: return "menu bar";
    case ROLE_MENU_ITEM: return "menu item";
    case ROLE_BUTTON: return "push button";
    case ROLE_SCROLL_PANE: return "scroll pane";
    case ROLE_SEPARATOR: return "separator";
    case ROLE_SLIDER: return "slider";
    case ROLE_PROGRESS: return "progress bar";
    case ROLE_TABS: return "page tab list";
    case ROLE_TAB: return "page tab";
    case ROLE_TEXT: return "text";
    case ROLE_APPLICATION: return "application";
    case ROLE_ENTRY: return "entry";
    }
    return "panel";
}
#define IS(s) !strcmp(name, s)
#define V at_g.g_variant_new
static void* at_accessible(const at_node* n, int node, const char* name, void* with) {
    const at_tree* t = at_now;
    if (IS("GetChildAtIndex")) {
        int i, c = n->first;
        at_g.g_variant_get(with, "(i)", &i);
        if (i < 0 || i >= n->count) return NULL;
        /* Mostly they are asked for one after the other, and those of a list follow each other. */
        if (c + i < (int)t->count && t->all[c + i].around == node && t->all[c + i].at == i) c += i;
        else while (i-- > 0) c = t->all[c].next;
        return V("(@(so))", at_ref(t, c));
    }
    if (IS("GetChildren")) {
        void* b = at_g.g_variant_builder_new("a(so)");
        char path[96];
        for (int c = n->first; c >= 0; c = t->all[c].next) at_g.g_variant_builder_add(b, "(so)", at_name, at_path(t->all[c].id, path));
        void* v = V("(a(so))", b);
        at_g.g_variant_builder_unref(b);
        return v;
    }
    if (IS("GetIndexInParent")) return V("(i)", node ? n->at : -1);
    if (IS("GetRelationSet")) return V("(a(ua(so)))", NULL);
    if (IS("GetRole")) return V("(u)", (uint32_t)n->role);
    if (IS("GetRoleName") || IS("GetLocalizedRoleName")) return V("(s)", at_role_name(n->role));
    if (IS("GetApplication")) return V("(@(so))", at_ref(t, 0));
    if (IS("GetState")) {
        void* b = at_g.g_variant_builder_new("au");
        at_g.g_variant_builder_add(b, "u", (uint32_t)n->states);
        at_g.g_variant_builder_add(b, "u", (uint32_t)(n->states >> 32));
        void* v = V("(au)", b);
        at_g.g_variant_builder_unref(b);
        return v;
    }
    void* b = at_g.g_variant_builder_new(IS("GetInterfaces") ? "as" : "a{ss}"), *v;
    if (IS("GetInterfaces")) {
        for (int k = 0; k < IF_COUNT; k++) if (at_interfaces(t, n) >> k & 1) at_g.g_variant_builder_add(b, "s", at_names[k]);
        v = V("(as)", b);
    } else {
        at_g.g_variant_builder_add(b, "{ss}", "toolkit", "Saanru");
        if (n->hint[0]) at_g.g_variant_builder_add(b, "{ss}", "placeholder-text", n->hint);
        const ds_item* i = at_item(t, n);
        if (i && i->rows) {
            char row[24], rows[24];
            snprintf(row, sizeof row, "%lld", (long long)i->row);
            snprintf(rows, sizeof rows, "%lld", (long long)i->rows);
            at_g.g_variant_builder_add(b, "{ss}", "posinset", row);
            at_g.g_variant_builder_add(b, "{ss}", "setsize", rows);
        }
        v = V("(a{ss})", b);
    }
    at_g.g_variant_builder_unref(b);
    return v;
}
static void* at_component(const at_node* n, int node, const char* name, void* with) {
    int a = 0, b = 0, box[4];
    uint32_t of = 0;
    const ds_item* i = at_item(at_now, n);
    if (IS("Contains") || IS("GetAccessibleAtPoint")) {
        at_g.g_variant_get(with, "(iiu)", &a, &b, &of);
        double p[2];
        at_point(n, a, b, of, p);
        double x = p[0], y = p[1];
        if (IS("Contains")) return V("(b)", x >= n->box[0] && y >= n->box[1] && x < n->box[0] + n->box[2] && y < n->box[1] + n->box[3]);
        return V("(@(so))", at_ref(at_now, at_under(node, x, y)));
    }
    if (IS("GetExtents")) { at_g.g_variant_get(with, "(u)", &of); at_box(n, n->box, of, box); return V("((iiii))", box[0], box[1], box[2], box[3]); }
    if (IS("GetPosition")) { at_g.g_variant_get(with, "(u)", &of); at_box(n, n->box, of, box); return V("(ii)", box[0], box[1]); }
    if (IS("GetSize")) { at_box(n, n->box, 1, box); return V("(ii)", box[2], box[3]); }
    if (IS("GetLayer")) return V("(u)", n->what == WHAT_WINDOW ? 7u : n->what == WHAT_MENU || n->what == WHAT_LINE ? 5u : 3u);
    if (IS("GetMDIZOrder")) return V("(n)", -1);
    if (IS("GetAlpha")) return V("(d)", 1.0);
    bool is_done = false;
    if (IS("GrabFocus") && i && n->states & ST(FOCUSABLE)) { at_want(n, DO_FOCUS, NULL, 0, 0); is_done = true; }
    if (IS("GrabFocus") && n->what == WHAT_LINE) is_done = at_act_soon(n, true);
    if (!strncmp(name, "ScrollTo", 8) && i) { at_want(n, DO_SHOW, NULL, 0, 0); is_done = true; }
    return V("(b)", is_done);
}

/* What can be done with a node: to press it, and to open its menu. */
static int at_actions(const at_node* n, const char* out[2]) {
    int count = 0;
    const ds_item* i = at_item(at_now, n);
    if (at_can_press(n)) out[count++] = n->role == ROLE_CHECK_BOX ? "toggle" : n->role == ROLE_COMBO_BOX ? "press" : "click";
    if (i && i->has_menu) out[count++] = "menu";
    return count;
}
/* As others write it: `<Control><Shift>z` behind two texts that we do not have. */
static void at_keys(const at_node* n, char out[96]) {
    const ds_entry* e = n->what == WHAT_ENTRY ? &at_now->bar.all[n->of] : n->what == WHAT_LINE ? &at_now->menu.all[n->of] : NULL;
    out[0] = 0;
    if (!e || !e->key) return;
    ds_entry bare = *e;
    char key[64];
    bare.held = 0;
    ds_keys_of(&bare, key);
    if (!key[1] && key[0] >= 'A' && key[0] <= 'Z') key[0] |= 32;
    snprintf(out, 96, ";;%s%s%s%s%s", e->held & 8 ? "<Control>" : "", e->held & 4 ? "<Alt>" : "", e->held & 1 ? "<Shift>" : "", e->held & 2 ? "<Super>" : "", key);
}
static void* at_action(const at_node* n, const char* name, void* with) {
    const char* all[2];
    char keys[96];
    int count = at_actions(n, all), i = 0;
    if (IS("GetActions")) {
        void* b = at_g.g_variant_builder_new("a(sss)");
        at_keys(n, keys);
        for (; i < count; i++) at_g.g_variant_builder_add(b, "(sss)", all[i], "", i ? "" : keys);
        void* v = V("(a(sss))", b);
        at_g.g_variant_builder_unref(b);
        return v;
    }
    at_g.g_variant_get(with, "(i)", &i);
    bool is_one = i >= 0 && i < count;
    if (IS("DoAction")) {
        if (!is_one) return V("(b)", 0);
        if (n->what == WHAT_ITEM) at_want(n, !strcmp(all[i], "menu") ? DO_MENU : DO_PRESS, NULL, 0, 0); else at_act_soon(n, false);
        return V("(b)", 1);
    }
    if (IS("GetKeyBinding")) { at_keys(n, keys); return V("(s)", i ? "" : keys); }
    return V("(s)", is_one && !IS("GetDescription") ? all[i] : "");
}

/* Selects by signs, in a text that is typed in or another one. Nobody goes through the other one with a caret. */
static bool at_select(const at_node* n, int64_t from, int64_t to) {
    const ds_item* i = at_item(at_now, n);
    if (!(n->states & ST(EDITABLE)) && !(i && i->can_select)) return false;
    int64_t length = at_length(n->text);
    if (to < 0) to = length;
    if (from < 0 || from > length || to > length) return false;
    at_want(n, DO_SELECT, NULL, (int64_t)at_byte(n->text, from), (int64_t)at_byte(n->text, to));
    return true;
}
/* Asks the program where something is, by bytes. */
static bool at_where(const at_node* n, int what, int64_t a, int64_t b, int64_t out[4]) {
    if (!at_has_places(at_now, n)) return false;
    const ds_item* i = at_item(at_now, n);
    return kw_ask_where(at_now->parts[n->part].number, i->node, i->ident, what, a, b, out);
}
/* The line that a sign is in, as it is broken to fit. The same one is often asked for several times. */
static bool at_line(const at_node* n, int64_t offset, int64_t out[2]) {
    static struct { int64_t serial, id, part[2]; } last;
    if (last.serial == at_serial && last.id == n->id && offset >= last.part[0] && offset < last.part[1]) { memcpy(out, last.part, sizeof last.part); return true; }
    int64_t is[4];
    if (!at_where(n, WHERE_LINE, (int64_t)at_byte(n->text, offset), 0, is)) return false;
    last.serial = at_serial;
    last.id = n->id;
    last.part[0] = out[0] = at_chars(n->text, (size_t)is[0]);
    last.part[1] = out[1] = at_chars(n->text, (size_t)is[1]);
    return true;
}
static void at_part_of(const at_node* n, int64_t offset, int by, int64_t out[2]) { if (by != BY_LINE || !at_line(n, offset, out)) at_part(n->text, offset, by, out); }
static void* at_text(const at_node* n, const char* name, void* with) {
    const char* s = n->text;
    int a = 0, b = 0, box[4];
    uint32_t by = 0;
    int64_t length = at_length(s), part[2];
    bool is_at = IS("GetTextAtOffset"), is_before = IS("GetTextBeforeOffset"), is_after = IS("GetTextAfterOffset");
    if (IS("GetStringAtOffset") || is_at || is_before || is_after) {
        at_g.g_variant_get(with, "(iu)", &a, &by);
        /* The older calls know two kinds of words, sentences and lines, by where they begin or end. */
        if (is_at || is_before || is_after) by = by == 0 ? BY_CHAR : by < 3 ? BY_WORD : by < 5 ? BY_SENTENCE : BY_LINE;
        at_part_of(n, a < 0 ? 0 : a > length ? length : a, by > BY_PARAGRAPH ? BY_CHAR : (int)by, part);
        if (is_before) { if (part[0]) at_part_of(n, part[0] - 1, (int)by, part); else part[1] = 0; }
        if (is_after) { if (part[1] < length) at_part_of(n, part[1], (int)by, part); else part[0] = length; }
        size_t from = at_byte(s, part[0]);
        char* p = strndup(s + from, at_byte(s + from, part[1] - part[0]));
        if (!p) abort();
        void* v = V("(sii)", p, (int)part[0], (int)part[1]);
        free(p);
        return v;
    }
    if (IS("GetText")) {
        at_g.g_variant_get(with, "(ii)", &a, &b);
        if (b < 0 || b > length) b = (int)length;
        if (a < 0) a = 0;
        size_t from = at_byte(s, a);
        char* p = strndup(s + from, a < b ? at_byte(s + from, b - a) : 0);
        if (!p) abort();
        void* v = V("(s)", p);
        free(p);
        return v;
    }
    if (IS("GetCharacterAtOffset")) { at_g.g_variant_get(with, "(i)", &a); return V("(i)", a < 0 || a >= length ? 0 : (int)at_sign(s + at_byte(s, a))); }
    if (IS("GetAttributeValue")) return V("(s)", "");
    if (IS("GetAttributes") || IS("GetAttributeRun")) return V("(a{ss}ii)", NULL, 0, (int)length);
    if (IS("GetDefaultAttributes") || IS("GetDefaultAttributeSet")) return V("(a{ss})", NULL);
    if (IS("GetCharacterExtents") || IS("GetRangeExtents")) {
        if (IS("GetRangeExtents")) at_g.g_variant_get(with, "(iiu)", &a, &b, &by); else { at_g.g_variant_get(with, "(iu)", &a, &by); b = a + 1; }
        if (b < 0 || b > length) b = (int)length;
        if (a < 0) a = 0;
        if (a > b) a = b;
        int64_t is[4];
        bool is_known = at_where(n, WHERE_BOX, (int64_t)at_byte(s, a), (int64_t)at_byte(s, b), is);
        double c[4];
        for (int i = 0; i < 4; i++) c[i] = is_known ? (double)is[i] / 64 : n->box[i];
        at_box(n, c, by, box);
        return V("(iiii)", box[0], box[1], box[2], box[3]);
    }
    if (IS("GetOffsetAtPoint")) {
        double p[2];
        int64_t is[4];
        at_g.g_variant_get(with, "(iiu)", &a, &b, &by);
        at_point(n, a, b, by, p);
        /* The middle of a pixel. */
        return V("(i)", at_where(n, WHERE_LETTER, (int64_t)((p[0] + 0.5) * 64), (int64_t)((p[1] + 0.5) * 64), is) ? (int)at_chars(s, (size_t)is[0]) : -1);
    }
    if (IS("GetBoundedRanges")) return V("(a(iisv))", NULL);
    bool has_some = n->from != n->to;
    if (IS("GetNSelections")) return V("(i)", has_some ? 1 : 0);
    if (IS("GetSelection")) { at_g.g_variant_get(with, "(i)", &a); return V("(ii)", has_some && !a ? (int)n->from : 0, has_some && !a ? (int)n->to : 0); }
    bool is_done = false;
    if (IS("SetCaretOffset")) { at_g.g_variant_get(with, "(i)", &a); is_done = at_is_typed_in(n) && at_select(n, a, a); }
    if (IS("AddSelection")) { at_g.g_variant_get(with, "(ii)", &a, &b); is_done = !has_some && at_select(n, a, b); }
    if (IS("RemoveSelection")) { at_g.g_variant_get(with, "(i)", &a); is_done = has_some && !a && at_select(n, n->caret, n->caret); }
    if (IS("SetSelection")) { int i; at_g.g_variant_get(with, "(iii)", &i, &a, &b); is_done = !i && at_select(n, a, b); }
    if (!strncmp(name, "ScrollSubstring", 15) && n->what == WHAT_ITEM) { at_want(n, DO_SHOW, NULL, 0, 0); is_done = true; }
    return V("(b)", is_done);
}

/* Writes `with` for what is between two signs. The caret goes behind it. */
static bool at_write(int node, int64_t from, int64_t to, const char* with, size_t n) {
    const at_node* e = &at_now->all[node];
    int64_t length = at_length(e->text);
    if (to < 0 || to > length) to = length;
    if (!(e->states & ST(EDITABLE)) || from < 0 || from > to) return false;
    size_t a = at_byte(e->text, from), b = at_byte(e->text, to), all = strlen(e->text);
    char* s = malloc(a + n + all - b + 1);
    if (!s) abort();
    memcpy(s, e->text, a);
    memcpy(s + a, with, n);
    memcpy(s + a + n, e->text + b, all - b + 1);
    at_want(e, DO_WRITE, s, 0, 0);
    if (node == at_now->focus) at_want(e, DO_SELECT, NULL, (int64_t)(a + n), (int64_t)(a + n));
    free(s);
    return true;
}
static void* at_editable(const at_node* n, int node, const char* name, void* with) {
    const char* s = "";
    int a = 0, b = 0, count = -1;
    if (IS("SetTextContents")) {
        void* text = ds_g.g_variant_get_child_value(with, 0);
        bool can = n->states & ST(EDITABLE);
        if (can) at_want(n, DO_WRITE, ds_g.g_variant_get_string(text, NULL), 0, 0);
        ds_g.g_variant_unref(text);
        return V("(b)", can);
    }
    if (IS("InsertText")) {
        at_g.g_variant_get(with, "(i&si)", &a, &s, &count);
        if (a < 0) a = (int)at_length(n->text);
        return V("(b)", at_write(node, a, a, s, count < 0 ? strlen(s) : at_byte(s, count)));
    }
    if (IS("PasteText")) {
        at_g.g_variant_get(with, "(i)", &a);
        char* text = ds_pasted(false);
        at_clean(&text);
        bool is_done = text && at_write(node, a, a, text, strlen(text));
        free(text);
        return V("(b)", is_done);
    }
    at_g.g_variant_get(with, "(ii)", &a, &b);
    if (!IS("DeleteText")) {
        int64_t length = at_length(n->text);
        if (b < 0 || b > length) b = (int)length;
        size_t from = at_byte(n->text, a);
        if (a >= 0 && a < b) ds_copy(n->text + from, (int64_t)at_byte(n->text + from, b - a), false);
        if (IS("CopyText")) return V("()");
    }
    return V("(b)", at_write(node, a, b, "", 0));
}
/* Of a menu that is open: one line is chosen, or none. */
static void* at_selection(const at_node* n, int node, const char* name, void* with) {
    int i = 0, chosen = at_now->selected_in == node ? at_now->selected : -1;
    bool has_number = !IS("SelectAll") && !IS("ClearSelection");
    if (has_number) at_g.g_variant_get(with, "(i)", &i);
    if (IS("GetSelectedChild")) return i || chosen < 0 ? NULL : V("(@(so))", at_ref(at_now, chosen));
    if (IS("IsChildSelected")) return V("(b)", chosen >= 0 && at_now->all[chosen].at == i);
    if (!IS("SelectChild")) return V("(b)", 0);
    for (int c = n->first; c >= 0; c = at_now->all[c].next) if (at_now->all[c].at == i) return V("(b)", at_act_soon(&at_now->all[c], true));
    return V("(b)", 0);
}

static void at_called(void* c, const char* who, const char* path, const char* interface, const char* name, void* with, void* call, void* of) {
    (void)who; (void)of;
    int64_t id;
    int node = -1;
    if (c == at_bus) at_look();
    if (c == at_bus && at_id(path, &id)) node = at_find(at_now, id);
    if (node < 0) { at_g.g_dbus_method_invocation_return_dbus_error(call, "org.freedesktop.DBus.Error.UnknownObject", "it is gone"); return; }
    const at_node* n = &at_now->all[node];
    const char* s = interface + sizeof A11Y - 1;
    void* v = !strcmp(s, "Accessible") ? at_accessible(n, node, name, with) : !strcmp(s, "Component") ? at_component(n, node, name, with) : !strcmp(s, "Action") ? at_action(n, name, with)
            : !strcmp(s, "Text") && n->text ? at_text(n, name, with) : !strcmp(s, "EditableText") && at_is_typed_in(n) ? at_editable(n, node, name, with)
            : !strcmp(s, "Selection") ? at_selection(n, node, name, with) : !strcmp(s, "Application") ? V("(s)", at_locale()) : NULL;
    if (v) at_g.g_dbus_method_invocation_return_value(call, v);
    else at_g.g_dbus_method_invocation_return_dbus_error(call, "org.freedesktop.DBus.Error.InvalidArgs", "there is none");
}
static void* at_property(void* c, const char* who, const char* path, const char* interface, const char* name, ds_gerror** e, void* of) {
    (void)who; (void)of; (void)interface;
    int64_t id;
    int node = -1;
    if (c == at_bus) at_look();
    if (c == at_bus && at_id(path, &id)) node = at_find(at_now, id);
    const at_node* n = node < 0 ? NULL : &at_now->all[node];
    const char* actions[2];
    if (n && IS("Name")) return V("s", n->name);
    if (n && IS("Parent")) return node ? at_ref(at_now, n->around) : V("(so)", at_desktop_name, at_desktop);
    if (n && IS("ChildCount")) return V("i", n->count);
    const ds_item* i = n ? at_item(at_now, n) : NULL;
    if (i && i->has_range) {
        char text[32];
        if (IS("CurrentValue")) return V("d", i->now);
        if (IS("MinimumValue")) return V("d", i->least);
        if (IS("MaximumValue")) return V("d", i->most);
        if (IS("MinimumIncrement")) return V("d", n->role == ROLE_SLIDER ? i->step : 0.0);
        if (IS("Text")) { snprintf(text, sizeof text, "%g", i->now); return V("s", text); }
    }
    if (n && IS("Description")) return V("s", at_tip(at_now, n));
    if (IS("Description") || IS("AccessibleId") || IS("HelpText") || IS("Version")) return V("s", "");
    if (IS("Locale")) return V("s", at_locale());
    if (IS("ToolkitName")) return V("s", "Saanru");
    if (IS("AtspiVersion")) return V("s", "2.1");
    if (IS("Id")) return V("i", at_app_id);
    if (n && IS("NActions")) return V("i", at_actions(n, actions));
    if (n && n->text && IS("CharacterCount")) return V("i", (int)at_length(n->text));
    if (n && IS("CaretOffset")) return V("i", (int)n->caret);
    if (n && IS("NSelectedChildren")) return V("i", at_now->selected_in == node && at_now->selected >= 0 ? 1 : 0);
    at_g.g_set_error_literal(e, at_g.g_dbus_error_quark(), 41, "it is gone");       /* no such object */
    return NULL;
}
static int at_set(void* c, const char* who, const char* path, const char* interface, const char* name, void* v, ds_gerror** e, void* of) {
    (void)who; (void)interface; (void)e; (void)of;
    /* Only the number of the program can be set, and that of a slider. */
    if (IS("Id")) { at_app_id = ds_g.g_variant_get_int32(v); return 1; }
    int64_t id;
    int node = -1;
    if (c == at_bus) at_look();
    if (c == at_bus && at_id(path, &id)) node = at_find(at_now, id);
    if (node >= 0 && at_now->all[node].role == ROLE_SLIDER && at_now->all[node].states & ST(ENABLED)) {
        double to;
        char text[40];
        at_g.g_variant_get(v, "d", &to);
        snprintf(text, sizeof text, "%.17g", to);
        if (isfinite(to)) at_want(&at_now->all[node], DO_WRITE, text, 0, 0);
        return 1;
    }
    at_g.g_set_error_literal(e, at_g.g_dbus_error_quark(), 41, "it is gone");
    return 0;
}
static void at_cached(void* c, const char* who, const char* path, const char* interface, const char* name, void* with, void* call, void* of) {
    (void)who; (void)path; (void)interface; (void)name; (void)with; (void)of;
    void* b = at_g.g_variant_builder_new("a((so)(so)(so)iiassusau)");
    if (c == at_bus) at_look();
    for (size_t i = 0; c == at_bus && i < at_now->count; i++) at_g.g_variant_builder_add(b, "@((so)(so)(so)iiassusau)", at_summary(at_now, (int)i));
    at_g.g_dbus_method_invocation_return_value(call, V("(a((so)(so)(so)iiassusau))", b));
    at_g.g_variant_builder_unref(b);
}
#undef V
#undef IS
static const at_calls at_node_calls = { .call = at_called, .get = at_property, .set = at_set }, at_cache_calls = { .call = at_cached };
static char** at_list(void* c, const char* who, const char* path, void* of) { (void)c; (void)who; (void)path; (void)of; return NULL; }
/* What a node can do. This is asked before every call. */
static void** at_interfaces_of(void* c, const char* who, const char* path, const char* name, void* of) {
    (void)who; (void)of;
    int64_t id;
    int node = c == at_bus && name && at_id(path, &id) ? at_find(at_now, id) : -1, count = 0;
    if (node < 0) return NULL;
    void** all = at_g.g_malloc((IF_COUNT + 1) * sizeof *all);
    for (int k = 0; k < IF_COUNT; k++) if (at_interfaces(at_now, &at_now->all[node]) >> k & 1) all[count++] = at_g.g_dbus_interface_info_ref(at_infos[k]);
    all[count] = NULL;
    return all;
}
static const at_calls* at_calls_of(void* c, const char* who, const char* path, const char* interface, const char* node, void** out, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)node; (void)of;
    *out = NULL;
    return &at_node_calls;
}
static const at_subtree at_node_tree = { .list = at_list, .interfaces = at_interfaces_of, .calls = at_calls_of };

/* ---- When there is a reader, and when not. */
/* There is a connection: whoever asks there gets answers from now on. */
static void at_begin(void* bus) {
    const char* name = ds_g.g_dbus_connection_get_unique_name(bus);
    snprintf(at_name, sizeof at_name, "%s", name ? name : "");
    at_desktop_name[0] = 0;
    snprintf(at_desktop, sizeof at_desktop, "/org/a11y/atspi/null");
    at_bus = bus;
    atomic_store(&at_has_panels, true);
    at_take();
    at_g.g_dbus_connection_register_subtree(bus, "/org/a11y/atspi/accessible", &at_node_tree, 1, NULL, NULL, NULL);
    at_g.g_dbus_connection_register_object(bus, "/org/a11y/atspi/cache", at_cache_info, &at_cache_calls, NULL, NULL, NULL);
    atomic_store(&at_is_on, true);
}
/* With a reader the program hands out its items after every frame, and else only when they are asked for. */
static void at_has_reader(bool is) {
    pthread_mutex_lock(&kw_lock);
    bool was = ds_has_reader;
    ds_has_reader = is;
    pthread_mutex_unlock(&kw_lock);
    if (!is || was) return;
    atomic_store(&at_has_panels, true);
    pthread_mutex_lock(&ds_lock);
    for (size_t i = 0; i < ds_all_count; i++) kw_push((kw_event){ .kind = EV_READ, .window = ds_all[i]->of->number });
    pthread_mutex_unlock(&ds_lock);
}
#define REGISTRY "org.a11y.atspi.Registry"
static bool at_speaks;                          /* the desktop says that there is a screen reader */
static bool at_is_counting, at_counts_again;
static void at_count(void);
static void at_counted(void* c, void* result, void* of) {
    (void)of;
    void* v = at_g.g_dbus_connection_call_finish(c, result, NULL), *all = v ? ds_g.g_variant_get_child_value(v, 0) : NULL;
    if (c == at_bus) {
        at_is_counting = false;
        if (all) at_has_reader(at_speaks || ds_g.g_variant_n_children(all) > 0);
        if (at_counts_again) at_count();
    }
    if (all) ds_g.g_variant_unref(all);
    if (v) ds_g.g_variant_unref(v);
}
/* ---- Keys go to a reader first, which has commands of its own. On X11 it takes them from the server, but Wayland shows a key to nobody but
   the window. The main thread goes on meanwhile, and keys wait in their order: a reader that says nothing for half a second is not asked
   again until the registry answers. */
#define KEYS_PATH "/org/a11y/atspi/registry/deviceeventcontroller"
typedef struct { uint32_t key, sym, held; int64_t window, mods; bool is_down, is_text; char text[64]; } at_key;
static at_key* at_waiting;                      /* only for the main thread: those that wait, of which the first one was sent */
static size_t at_key_count, at_key_room;
static void at_count_keys(void);
static void at_send_key(void);
static void at_key_done(void* of) {
    at_key k = at_waiting[0];
    memmove(at_waiting, at_waiting + 1, --at_key_count * sizeof *at_waiting);
    sys_window* o = ds_of(k.window);
    if (o) kw_on = o->of;
    if (of) in_alt_alone = false; else if (o) in_key_counts(k.key, k.sym, k.mods, k.is_down);
    if (at_key_count) at_send_key();
}
static void at_key_answered(void* c, void* result, void* of) {
    (void)of;
    void* v = at_g.g_dbus_connection_call_finish(c, result, NULL);
    int is_taken = 0;
    if (v) { at_g.g_variant_get(v, "(b)", &is_taken); ds_g.g_variant_unref(v); }
    else if (c == at_bus) { atomic_store(&at_wants_keys, false); at_count_keys(); }
    ds_do(at_key_done, (void*)(intptr_t)is_taken);
}
/* The registry says of itself that it wants `uiuuisb`, but reads this. */
static int at_ask_key(void* of) {
    at_key* k = of;
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    if (at_bus) at_g.g_dbus_connection_call(at_bus, REGISTRY, KEYS_PATH, A11Y "DeviceEventController", "NotifyListenersSync",
        at_g.g_variant_new("((uiiiisb))", k->is_down ? 0u : 1u, (int)k->sym, (int)k->key, (int)k->held, (int)(now.tv_sec * 1000 + now.tv_nsec / 1000000), k->text, k->is_text),
        "(b)", 0, 500, NULL, at_key_answered, NULL);
    else ds_do(at_key_done, NULL);
    free(k);
    return 0;
}
static void at_send_key(void) {
    at_key* k = malloc(sizeof *k);
    if (!k) abort();
    *k = at_waiting[0];
    ds_g.g_main_context_invoke(at_context, at_ask_key, k);
}
static bool at_takes_key(uint32_t key, uint32_t sym, int64_t mods, bool is_down) {
    if (!at_key_count && !atomic_load(&at_wants_keys)) return false;
    /* One that is held down comes only as fast as it is answered. */
    if (at_key_count > 1 && is_down && at_waiting[at_key_count - 1].is_down && at_waiting[at_key_count - 1].key == key) return true;
    at_key k = { .window = kw_on->number, .key = key, .sym = sym, .mods = mods, .is_down = is_down, .held = in_x.xkb_state_serialize_mods(in_keys.state, 8) & 255 };
    in_x.xkb_keysym_to_utf8(sym, k.text, sizeof k.text);
    k.is_text = (unsigned char)k.text[0] > 32 && k.text[0] != 127;
    if (!k.is_text) in_x.xkb_keysym_get_name(sym, k.text, sizeof k.text);
    at_waiting = kw_grown(at_waiting, at_key_count, &at_key_room, sizeof *at_waiting);
    at_waiting[at_key_count++] = k;
    if (at_key_count == 1) at_send_key();
    return true;
}
static bool at_is_counting_keys, at_counts_keys_again;
static void at_keys_counted(void* c, void* result, void* of) {
    (void)of;
    void* v = at_g.g_dbus_connection_call_finish(c, result, NULL), *all = v ? ds_g.g_variant_get_child_value(v, 0) : NULL;
    if (c == at_bus) {
        at_is_counting_keys = false;
        atomic_store(&at_wants_keys, all && ds_g.g_variant_n_children(all) > 0);
        if (at_counts_keys_again) at_count_keys();
    }
    if (all) ds_g.g_variant_unref(all);
    if (v) ds_g.g_variant_unref(v);
}
static void at_count_keys(void) {
    at_counts_keys_again = at_is_counting_keys;
    if (at_is_counting_keys) return;
    at_is_counting_keys = true;
    at_g.g_dbus_connection_call(at_bus, REGISTRY, KEYS_PATH, A11Y "DeviceEventController", "GetKeystrokeListeners", NULL, NULL, 0, -1, NULL, at_keys_counted, NULL);
}

/* Whether anybody wants to hear of events. */
static void at_count(void) {
    at_counts_again = at_is_counting;
    if (at_is_counting) return;
    at_is_counting = true;
    at_g.g_dbus_connection_call(at_bus, REGISTRY, "/org/a11y/atspi/registry", REGISTRY, "GetRegisteredEvents", NULL, "(a(ss))", 0, -1, NULL, at_counted, NULL);
}
static void at_listeners_changed(void* c, const char* who, const char* path, const char* interface, const char* what, void* with, void* of) {
    (void)who; (void)path; (void)interface; (void)what; (void)with; (void)of;
    if (c != at_bus) return;
    at_count();
    at_count_keys();
}
/* The registry knows us. A reader that was there before hears that the window is active. */
static void at_embedded(void* c, void* result, void* of) {
    (void)of;
    void* v = at_g.g_dbus_connection_call_finish(c, result, NULL);
    if (!v) return;
    if (c == at_bus) {
        const char* name, *path;
        at_g.g_variant_get(v, "((&s&o))", &name, &path);
        snprintf(at_desktop_name, sizeof at_desktop_name, "%s", name);
        snprintf(at_desktop, sizeof at_desktop, "%s", path);
        at_take();
        if (at_now->active >= 0) {
            int64_t window = at_now->all[at_now->parts[at_now->active].node].id;
            at_emit(window, "Window", "Activate", "", 0, 0, NULL);
            at_tell_state(window, "active", true);
            if (at_now->focus >= 0) at_tell_state(at_now->all[at_now->focus].id, "focused", true);
        }
    }
    ds_g.g_variant_unref(v);
}
static void at_stop(void) {
    if (!at_bus) return;
    void* bus = at_bus;
    atomic_store(&at_is_on, false);
    atomic_store(&at_wants_keys, false);
    at_has_reader(false);
    pthread_mutex_lock(&kw_lock);
    ds_asked_at = 0;
    for (size_t i = 0; i < ds_all_count; i++) ds_all[i]->items_frame = -1;     /* the next reader needs them all again */
    pthread_mutex_unlock(&kw_lock);
    at_bus = NULL;
    at_is_counting = at_counts_again = at_is_counting_keys = at_counts_keys_again = false;
    at_g.g_dbus_connection_close_sync(bus, NULL, NULL);
    at_g.g_object_unref(bus);
    at_forget(at_now);
}
/* If this bus cannot be reached, the window goes on without it. */
static void at_start(void) {
    char* address = NULL;
    const char* given = getenv("AT_SPI_BUS_ADDRESS");
    if (given && *given) address = strdup(given);
    else {
        void* v = ds_g.g_dbus_connection_call_sync(ds_bus, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress", NULL, "(s)", 0, 10000, NULL, NULL);
        if (!v) return;
        void* s = ds_g.g_variant_get_child_value(v, 0);
        address = strdup(ds_g.g_variant_get_string(s, NULL));
        ds_g.g_variant_unref(s);
        ds_g.g_variant_unref(v);
    }
    at_load();
    void* bus = address && *address ? at_g.g_dbus_connection_new_for_address_sync(address, 1 | 8, NULL, NULL, NULL) : NULL;     /* as a client of a bus */
    free(address);
    if (!bus) return;
    at_begin(bus);
    ds_g.g_dbus_connection_signal_subscribe(bus, REGISTRY, REGISTRY, "EventListenerRegistered", NULL, NULL, 0, at_listeners_changed, NULL, NULL);
    ds_g.g_dbus_connection_signal_subscribe(bus, REGISTRY, REGISTRY, "EventListenerDeregistered", NULL, NULL, 0, at_listeners_changed, NULL, NULL);
    ds_g.g_dbus_connection_signal_subscribe(bus, REGISTRY, A11Y "DeviceEventListener", NULL, NULL, NULL, 0, at_listeners_changed, NULL, NULL);
    at_has_reader(at_speaks);
    at_count();
    at_count_keys();
    at_g.g_dbus_connection_call(bus, REGISTRY, "/org/a11y/atspi/accessible/root", A11Y "Socket", "Embed", at_g.g_variant_new("((so))", at_name, "/org/a11y/atspi/accessible/root"), "((so))", 0, -1, NULL, at_embedded, NULL);
}
/* What the desktop says. Nothing is started for this question: a reader starts what answers it. */
static void at_ask_status(void) {
    void* v = ds_g.g_dbus_connection_call_sync(ds_bus, "org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "GetAll", ds_g.g_variant_new_parsed("('org.a11y.Status',)"), "(a{sv})", 1, 2000, NULL, NULL);
    bool is_on = false, speaks = false;
    if (v) {
        void* all = ds_g.g_variant_get_child_value(v, 0), *a = ds_g.g_variant_lookup_value(all, "IsEnabled", "b"), *b = ds_g.g_variant_lookup_value(all, "ScreenReaderEnabled", "b");
        is_on = a && ds_g.g_variant_get_boolean(a);
        speaks = b && ds_g.g_variant_get_boolean(b);
        if (a) ds_g.g_variant_unref(a);
        if (b) ds_g.g_variant_unref(b);
        ds_g.g_variant_unref(all);
        ds_g.g_variant_unref(v);
    }
    at_speaks = speaks;
    if (!is_on && !speaks) { at_stop(); return; }
    if (!at_bus) at_start(); else { if (speaks) at_has_reader(true); at_count(); }
}
static void at_status_changed(void* c, const char* who, const char* path, const char* interface, const char* what, void* with, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)what; (void)with; (void)of;
    at_ask_status();
}
/* What has the bus for this came or went, and that bus with it. */
static void at_owner_changed(void* c, const char* who, const char* path, const char* interface, const char* what, void* with, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)what; (void)with; (void)of;
    at_stop();
    at_ask_status();
}
/* On the thread for D-Bus, with `ds_bus`. */
static void at_watch(void) {
    at_context = ds_bus_context;
    ds_g.g_dbus_connection_signal_subscribe(ds_bus, "org.a11y.Bus", "org.freedesktop.DBus.Properties", "PropertiesChanged", "/org/a11y/bus", "org.a11y.Status", 0, at_status_changed, NULL, NULL);
    ds_g.g_dbus_connection_signal_subscribe(ds_bus, "org.freedesktop.DBus", "org.freedesktop.DBus", "NameOwnerChanged", "/org/freedesktop/DBus", "org.a11y.Bus", 0, at_owner_changed, NULL, NULL);
    at_ask_status();
}

/* ---- What another program finds in this one, for tests: `read` in a play script. It asks over D-Bus as others do, but without a
   bus between the two, so that a test needs none and nobody else sees its window. It says what it finds in the words that the Mac has for it. */
static void* at_asker, *at_asker_context;
static char at_window_path[96];                 /* the window that the test is about */
static int64_t at_window_is;
static int at_above(void) {
    double above = 0;
    pthread_mutex_lock(&ds_lock);
    sys_window* o = ds_of(at_window_is);
    if (o) { kw_on = o->of; above = ds_above(); }
    kw_on = &kw_first;
    pthread_mutex_unlock(&ds_lock);
    return (int)lround(above);
}
static char at_last_told[512];                  /* one change can be several events here */
static void* at_ask(const char* path, const char* interface, const char* what, void* with, const char* type) {
    return ds_g.g_dbus_connection_call_sync(at_asker, NULL, path, interface, what, with, type, 0, 5000, NULL, NULL);
}
static void at_drop(void* v) { if (v) ds_g.g_variant_unref(v); }
/* Asks for one text or one number. */
static char* at_ask_text(const char* path, const char* interface, const char* what, void* with) {
    void* v = at_ask(path, interface, what, with, NULL);
    const char* s = "";
    if (v) at_g.g_variant_get(v, "(&s)", &s);
    char* out = strdup(s);
    if (!out) abort();
    at_drop(v);
    return out;
}
static int at_ask_number(const char* path, const char* interface, const char* what, void* with, const char* type) {
    void* v = at_ask(path, interface, what, with, NULL);
    int n = 0;
    if (v) at_g.g_variant_get(v, type, &n);
    at_drop(v);
    return n;
}
static char* at_ask_name(const char* path) {
    void* v = at_ask(path, "org.freedesktop.DBus.Properties", "Get", at_g.g_variant_new("(ss)", at_names[0], "Name"), "(v)"), *in = NULL;
    if (v) at_g.g_variant_get(v, "(v)", &in);
    char* out = strdup(in ? ds_g.g_variant_get_string(in, NULL) : "");
    if (!out) abort();
    at_drop(in);
    at_drop(v);
    return out;
}
/* A number of a slider and the like, if it has that. */
static bool at_ask_real(const char* path, const char* what, double* out) {
    void* v = at_ask(path, "org.freedesktop.DBus.Properties", "Get", at_g.g_variant_new("(ss)", at_names[7], what), "(v)"), *in = NULL;
    if (v) at_g.g_variant_get(v, "(v)", &in);
    if (in) at_g.g_variant_get(in, "d", out);
    bool is = in;
    at_drop(in);
    at_drop(v);
    return is;
}
/* From where it is, it goes one step on or back, or to `to`. */
static void at_ask_slide(const char* path, int by, double to) {
    double now = 0, step = 0;
    if (by && at_ask_real(path, "CurrentValue", &now) && at_ask_real(path, "MinimumIncrement", &step)) to = now + by * step;
    at_drop(at_ask(path, "org.freedesktop.DBus.Properties", "Set", at_g.g_variant_new("(ssv)", at_names[7], "CurrentValue", at_g.g_variant_new("d", to)), NULL));
}
static const char* at_word(int role) {
    switch (role) {
    case ROLE_LABEL: return "AXStaticText";
    case ROLE_BUTTON: return "AXButton";
    case ROLE_ENTRY: return "AXTextField";
    case ROLE_TEXT: return "AXTextArea";
    case ROLE_CHECK_BOX: return "AXCheckBox";
    case ROLE_SCROLL_PANE: return "AXScrollArea";
    case ROLE_LIST: return "AXList";
    case ROLE_IMAGE: return "AXImage";
    case ROLE_COMBO_BOX: return "AXPopUpButton";
    case ROLE_SLIDER: return "AXSlider";
    case ROLE_PROGRESS: return "AXProgressIndicator";
    case ROLE_TABS: return "AXTabGroup";
    case ROLE_TAB: return "AXRadioButton";
    case ROLE_FRAME: return "AXWindow";
    case ROLE_PANEL: return "AXGroup";
    }
    return at_role_name(role);
}
static int at_ask_role(const char* path) { return at_ask_number(path, at_names[0], "GetRole", NULL, "(u)"); }
static void at_read_one(const char* path, int depth) {
    int role = at_ask_role(path);
    char* name = at_ask_name(path);
    bool is_typed_in = role == ROLE_ENTRY || role == ROLE_TEXT, has_text = is_typed_in || role == ROLE_LABEL || role == ROLE_COMBO_BOX;
    uint32_t low = 0, high = 0;
    void* states = at_ask(path, at_names[0], "GetState", NULL, "(au)"), *both = states ? ds_g.g_variant_get_child_value(states, 0) : NULL;
    if (both) for (size_t i = 0; i < 2; i++) { void* one = ds_g.g_variant_get_child_value(both, i); *(i ? &high : &low) = ds_g.g_variant_get_uint32(one); ds_g.g_variant_unref(one); }
    at_drop(both);
    at_drop(states);
    printf("%*s%s", depth * 2, "", at_word(role));
    if (role != ROLE_LABEL && name[0]) printf(" Description=%s", name);
    if (has_text) {
        char* text = at_ask_text(path, at_names[4], "GetText", at_g.g_variant_new("(ii)", 0, -1));
        if (text[0]) printf(" Value=%s", text);
        free(text);
    }
    if (role == ROLE_CHECK_BOX) printf(" Value=%d", low & ST(CHECKED) ? 1 : 0);
    if (role == ROLE_TAB) printf(" Value=%d", low & ST(SELECTED) ? 1 : 0);
    static const char* const numbers[][2] = { { "CurrentValue", "Value" }, { "MinimumValue", "MinValue" }, { "MaximumValue", "MaxValue" } };
    for (int i = 0; i < 3 && (role == ROLE_SLIDER || role == ROLE_PROGRESS); i++) { double x; if (at_ask_real(path, numbers[i][0], &x)) printf(" %s=%g", numbers[i][1], x); }
    void* more = at_ask(path, at_names[0], "GetAttributes", NULL, "(a{ss})"), *all = more ? ds_g.g_variant_get_child_value(more, 0) : NULL, *hint = all ? ds_g.g_variant_lookup_value(all, "placeholder-text", "s") : NULL;
    if (hint) printf(" PlaceholderValue=%s", ds_g.g_variant_get_string(hint, NULL));
    if (has_text) {
        int from = 0, to = 0;
        void* v = at_ask(path, at_names[4], "GetSelection", at_g.g_variant_new("(i)", 0), "(ii)");
        if (v) at_g.g_variant_get(v, "(ii)", &from, &to);
        at_drop(v);
        if (from == to) {
            void* in = NULL;
            if ((v = at_ask(path, "org.freedesktop.DBus.Properties", "Get", at_g.g_variant_new("(ss)", at_names[4], "CaretOffset"), "(v)"))) at_g.g_variant_get(v, "(v)", &in);
            if (in) from = to = ds_g.g_variant_get_int32(in);
            at_drop(in);
            at_drop(v);
        }
        if (is_typed_in || from != to) printf(" SelectedTextRange=%d+%d", from, to - from);
    }
    void* said = at_ask(path, "org.freedesktop.DBus.Properties", "Get", at_g.g_variant_new("(ss)", at_names[0], "Description"), "(v)"), *help = NULL;
    if (said) at_g.g_variant_get(said, "(v)", &help);
    if (help && ds_g.g_variant_get_string(help, NULL)[0]) printf(" Help=%s", ds_g.g_variant_get_string(help, NULL));
    at_drop(help);
    at_drop(said);
    if (!(low & ST(ENABLED))) printf(" disabled");
    if (low & ST(FOCUSED)) printf(" focused");
    /* Who can set a number can also go on and back by a step. */
    if (role == ROLE_SLIDER && low & ST(ENABLED)) printf(" AXIncrement AXDecrement");
    void* v = at_ask(path, at_names[3], "GetActions", NULL, "(a(sss))"), *actions = v ? ds_g.g_variant_get_child_value(v, 0) : NULL;
    for (size_t i = 0; actions && i < ds_g.g_variant_n_children(actions); i++) {
        const char* s;
        void* one = ds_g.g_variant_get_child_value(actions, i);
        at_g.g_variant_get(one, "(&s&s&s)", &s, NULL, NULL);
        printf(" %s", !strcmp(s, "menu") ? "AXShowMenu" : "AXPress");
        ds_g.g_variant_unref(one);
    }
    at_drop(actions);
    at_drop(v);
    void* row = all ? ds_g.g_variant_lookup_value(all, "posinset", "s") : NULL, *rows = all ? ds_g.g_variant_lookup_value(all, "setsize", "s") : NULL;
    if (row && rows) printf(" row %s of %s", ds_g.g_variant_get_string(row, NULL), ds_g.g_variant_get_string(rows, NULL));
    at_drop(rows);
    at_drop(row);
    at_drop(hint);
    at_drop(all);
    at_drop(more);
    int box[4] = { 0 };
    if ((v = at_ask(path, at_names[2], "GetExtents", at_g.g_variant_new("(u)", 1), "((iiii))"))) at_g.g_variant_get(v, "((iiii))", &box[0], &box[1], &box[2], &box[3]);
    at_drop(v);
    int above = at_above();
    printf(" at %d %d %d %d\n", box[0], box[1] - above, box[2], box[3]);
    free(name);
}
/* Calls `each` for what is in there, until it says that this was enough. */
static bool at_walk(const char* path, int depth, bool (*each)(const char* path, int depth, void* of), void* of) {
    void* v = at_ask(path, at_names[0], "GetChildren", NULL, "(a(so))"), *all = v ? ds_g.g_variant_get_child_value(v, 0) : NULL;
    bool is_done = false;
    for (size_t i = 0; all && !is_done && i < ds_g.g_variant_n_children(all); i++) {
        const char* name, *child;
        void* one = ds_g.g_variant_get_child_value(all, i);
        at_g.g_variant_get(one, "(&s&o)", &name, &child);
        /* The menu bar is not in the window on a Mac, and the buttons of a window are left out there. */
        int role = at_ask_role(child);
        if (depth || !strstr(child, "/own") || (role != ROLE_MENU_BAR && role != ROLE_BUTTON)) is_done = each(child, depth, of) || at_walk(child, depth + 1, each, of);
        ds_g.g_variant_unref(one);
    }
    at_drop(all);
    at_drop(v);
    return is_done;
}
static bool at_read_each(const char* path, int depth, void* of) { (void)of; at_read_one(path, depth); return false; }
typedef struct { const char* name; char path[96]; } at_wanted;
static bool at_is_wanted(const char* path, int depth, void* of) {
    (void)depth;
    at_wanted* w = of;
    char* name = at_ask_name(path);
    bool is = !strcmp(name, w->name);
    if (is) snprintf(w->path, sizeof w->path, "%s", path);
    free(name);
    return is;
}
static void at_told(void* c, const char* who, const char* path, const char* interface, const char* what, void* with, void* of) {
    (void)c; (void)who; (void)interface; (void)of;
    const char* detail, *word = NULL;
    int a, b;
    void* any, *more;
    at_g.g_variant_get(with, "(&sii@v@a{sv})", &detail, &a, &b, &any, &more);
    if (!strcmp(what, "ChildrenChanged")) { word = "AXLayoutChanged"; path = at_window_path; }
    if (!strcmp(what, "TextChanged") || (!strcmp(what, "PropertyChange") && !strcmp(detail, "accessible-value")) || (!strcmp(what, "StateChanged") && !strcmp(detail, "checked"))) word = "AXValueChanged";
    if (!strcmp(what, "StateChanged") && !strcmp(detail, "selected") && at_ask_role(path) == ROLE_TAB) word = "AXValueChanged";
    if (!strcmp(what, "StateChanged") && !strcmp(detail, "focused") && a) word = "AXFocusedUIElementChanged";
    if (!strcmp(what, "TextCaretMoved") || !strcmp(what, "TextSelectionChanged")) word = "AXSelectedTextChanged";
    ds_g.g_variant_unref(any);
    ds_g.g_variant_unref(more);
    if (!word) return;
    char* name = at_ask_name(path), line[sizeof at_last_told];
    snprintf(line, sizeof line, "%s %s", word, name);
    free(name);
    if (!strcmp(line, at_last_told)) return;
    memcpy(at_last_told, line, sizeof line);
    printf("told %s\n", line);
}
static void* at_wire(int file, bool is_server) {
    void* socket = at_g.g_socket_new_from_fd(file, NULL), *stream = at_g.g_socket_connection_factory_create_connection(socket);
    char* guid = is_server ? at_g.g_dbus_generate_guid() : NULL;
    void* c = at_g.g_dbus_connection_new_sync(stream, guid, is_server ? 2 : 1, NULL, NULL, NULL);
    ds_g.g_free(guid);
    at_g.g_object_unref(stream);
    at_g.g_object_unref(socket);
    if (!c) { fprintf(stderr, "error: `read` cannot ask this window\n"); exit(2); }
    return c;
}
/* The half that is asked, which else is the thread for D-Bus. */
static void* at_answer(void* of) {
    at_context = ds_g.g_main_context_new();
    ds_g.g_main_context_push_thread_default(at_context);
    void* bus = at_wire((int)(intptr_t)of, true);
    at_begin(bus);
    at_has_reader(true);
    sem_post(&ds_is_asked);
    ds_g.g_main_loop_run(ds_g.g_main_loop_new(at_context, 0));
    return NULL;
}
static void at_read_done(void* of);
/* `read`, `read at 20 30`, `read watch` for what is told from then on, or `read press Add`, `read more Volume`, `read less Volume`, `read focus Name`, `read show Row`, `read write Name=text`,
   `read select Name=1+2`. `read lines Name` says how a text is broken into lines, and `read place Name=1+2` where that part of it is, and which
   letter is in its middle. */
static void at_read_lines(const char* path) {
    char* all = at_ask_text(path, at_names[4], "GetText", at_g.g_variant_new("(ii)", 0, -1));
    int64_t length = at_length(all);
    for (int at = 0; at < length;) {
        const char* s;
        int from = 0, to = 0;
        void* v = at_ask(path, at_names[4], "GetStringAtOffset", at_g.g_variant_new("(iu)", at, BY_LINE), "(sii)");
        if (v) at_g.g_variant_get(v, "(&sii)", &s, &from, &to);
        if (v) printf("line %d+%d %.*s\n", from, to - from, (int)strcspn(s, "\n"), s);
        at_drop(v);
        if (to <= at) break;
        at = to;
    }
    free(all);
}
static void at_read_place(const char* path, int from, int to) {
    int box[4] = { 0 };
    void* v = at_ask(path, at_names[4], "GetRangeExtents", at_g.g_variant_new("(iiu)", from, to, 1), "(iiii)");
    if (v) at_g.g_variant_get(v, "(iiii)", &box[0], &box[1], &box[2], &box[3]);
    at_drop(v);
    int above = at_above();
    printf("place %d %d %s", box[1] - above, box[3], box[2] > 0 ? "wide" : "empty");
    /* In a longer one that depends on the font. */
    if (to - from <= 3) printf(", has %d", at_ask_number(path, at_names[4], "GetOffsetAtPoint", at_g.g_variant_new("(iiu)", box[0] + box[2] / 2, box[1] + box[3] / 2, 1), "(i)"));
    printf("\n");
}
static int at_read_now(void* of) {
    char* all = of, *step = strchr(all, ':') + 1, *rest = strchr(step, ' '), *with = NULL;
    at_window_is = atoll(all);
    snprintf(at_window_path, sizeof at_window_path, "%s", at_path(at_own(WHAT_WINDOW, 0, at_window_is), (char[96]){ 0 }));
    at_wanted w = { .name = "" };
    at_last_told[0] = 0;
    if (rest) *rest++ = 0; else rest = "";
    if (!*step) at_walk(at_window_path, 0, at_read_each, NULL);
    else if (!strcmp(step, "watch")) ds_g.g_dbus_connection_signal_subscribe(at_asker, NULL, A11Y "Event.Object", NULL, NULL, NULL, 0, at_told, NULL, NULL);
    else if (!strcmp(step, "at")) {
        int x = 0, y = 0;
        sscanf(rest, "%d %d", &x, &y);
        y += at_above();
        void* v = at_ask(at_window_path, at_names[2], "GetAccessibleAtPoint", at_g.g_variant_new("(iiu)", x, y, 1), "((so))");
        const char* name, *path;
        if (v) {
            at_g.g_variant_get(v, "((&s&o))", &name, &path);
            char* s = at_ask_name(path);
            int role = at_ask_role(path);
            printf("at %s\n", role == ROLE_FRAME || !s[0] ? at_word(role) : s);
            free(s);
            ds_g.g_variant_unref(v);
        }
    } else {
        with = strchr(rest, '=');
        if (with) *with++ = 0;
        w.name = rest;
        if (!at_walk(at_window_path, 0, at_is_wanted, &w)) printf("read %s: error -25212\n", step);     /* as the Mac says that there is none */
        else if (!strcmp(step, "press")) at_drop(at_ask(w.path, at_names[3], "DoAction", at_g.g_variant_new("(i)", 0), NULL));
        else if (!strcmp(step, "show")) at_drop(at_ask(w.path, at_names[2], "ScrollTo", at_g.g_variant_new("(u)", 6), NULL));
        else if (!strcmp(step, "focus")) at_drop(at_ask(w.path, at_names[2], "GrabFocus", NULL, NULL));
        else if (!strcmp(step, "more") || !strcmp(step, "less")) at_ask_slide(w.path, !strcmp(step, "more") ? 1 : -1, 0);
        else if (!strcmp(step, "write") && with && at_ask_role(w.path) == ROLE_SLIDER) at_ask_slide(w.path, 0, atof(with));
        else if (!strcmp(step, "write") && with) at_drop(at_ask(w.path, at_names[5], "SetTextContents", at_g.g_variant_new("(s)", with), NULL));
        else if (!strcmp(step, "lines")) at_read_lines(w.path);
        else if (!strcmp(step, "place") && with) {
            int from = 0, count = 0;
            sscanf(with, "%d+%d", &from, &count);
            at_read_place(w.path, from, from + count);
        } else if (!strcmp(step, "select") && with) {
            int from = 0, count = 0;
            sscanf(with, "%d+%d", &from, &count);
            at_drop(at_ask(w.path, at_names[4], "SetSelection", at_g.g_variant_new("(iii)", 0, from, from + count), NULL));
        }
    }
    free(all);
    ds_do(at_read_done, NULL);
    return 0;
}
static void* at_ask_for_tests(void* of) {
    at_asker_context = ds_g.g_main_context_new();
    ds_g.g_main_context_push_thread_default(at_asker_context);
    at_asker = at_wire((int)(intptr_t)of, false);
    sem_post(&ds_is_asked);
    ds_g.g_main_loop_run(ds_g.g_main_loop_new(at_asker_context, 0));
    return NULL;
}
static void at_read_done(void* of) { (void)of; ds_play_after(0.05); }
/* On the main thread, which goes on: the answers may need it. */
static void at_play(const char* step) {
    if (!at_asker) {
        int ends[2];
        pthread_t t;
        ds_open_glib();
        at_load();
        sem_init(&ds_is_asked, 0, 0);
        if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, ends) || pthread_create(&t, NULL, at_answer, (void*)(intptr_t)ends[0]) || pthread_detach(t)
            || pthread_create(&t, NULL, at_ask_for_tests, (void*)(intptr_t)ends[1]) || pthread_detach(t)) abort();
        for (int i = 0; i < 2; i++) while (sem_wait(&ds_is_asked)) {}
    }
    char* copy = malloc(strlen(step) + 32);
    if (!copy) abort();
    sprintf(copy, "%lld:%s", (long long)kw_on->number, step);
    ds_g.g_main_context_invoke(at_asker_context, at_read_now, copy);
}
