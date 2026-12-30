/* What `std/settings_page.kr` calls: texts that the browser keeps, by their names. `web_store.js` is the other half. */
#define KRAIT_STORE(name) __attribute__((import_module("krait_web"), import_name(name)))
/* How long the text with this name is in bytes, and puts it into memory. */
KRAIT_STORE("store_read") int32_t krait_store_js_read(const char* name, int32_t n);
KRAIT_STORE("store_copy") void krait_store_js_copy(char* to);
KRAIT_STORE("store_write") int32_t krait_store_js_write(const char* name, int32_t n, const char* text, int32_t text_n);

static krait_string krait_store_read(krait_str name) {
    int32_t n = krait_store_js_read(name.ptr, (int32_t)name.len);
    krait_string s = krait_string_alloc(n);
    krait_store_js_copy(s.ptr);
    s.len = n;
    return s;
}
static bool krait_store_write(krait_str name, krait_str text) { return krait_store_js_write(name.ptr, (int32_t)name.len, text.ptr, (int32_t)text.len) != 0; }
