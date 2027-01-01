/* What `std/settings_page.snru` calls: texts that the browser keeps, by their names. `web_store.js` is the other half. */
#define SAANRU_STORE(name) __attribute__((import_module("saanru_web"), import_name(name)))
/* How long the text with this name is in bytes, and puts it into memory. */
SAANRU_STORE("store_read") int32_t saanru_store_js_read(const char* name, int32_t n);
SAANRU_STORE("store_copy") void saanru_store_js_copy(char* to);
SAANRU_STORE("store_write") int32_t saanru_store_js_write(const char* name, int32_t n, const char* text, int32_t text_n);

static saanru_string saanru_store_read(saanru_str name) {
    int32_t n = saanru_store_js_read(name.ptr, (int32_t)name.len);
    saanru_string s = saanru_string_alloc(n);
    saanru_store_js_copy(s.ptr);
    s.len = n;
    return s;
}
static bool saanru_store_write(saanru_str name, saanru_str text) { return saanru_store_js_write(name.ptr, (int32_t)name.len, text.ptr, (int32_t)text.len) != 0; }
