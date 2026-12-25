/* What functions of Rust need of Krait: see `glue.rs`. */
void* krait_rust_alloc(int64_t bytes) { return krait_hdr_alloc(bytes); }
void krait_rust_keep(void* env) { if (env) KRAIT_RC_INC((krait_hdr*)env); }
void krait_rust_let_go(void* env, void (*drop)(void*)) { if (env && KRAIT_RC_DEC((krait_hdr*)env)) drop(env); }
void krait_rust_own(void* owners) { KRAIT_RC_INC((krait_hdr*)owners - 1); }
void krait_rust_disown(void* owners, void* value, void (*drop)(void*)) {
    krait_hdr* h = (krait_hdr*)owners - 1;
    if (KRAIT_RC_DEC(h)) { drop(value); krait_free(h); }
}
void krait_rust_print(const void* text, size_t len) { fwrite(text, 1, len, stdout); }
static const char* krait_rust_text(const char* text, int64_t len) {
    char* message = (char*)malloc((size_t)len + 1);
    if (!message) krait_no_memory();
    for (int64_t i = 0; i < len; i++) message[i] = text[i] ? text[i] : ' ';
    message[len] = 0;
    return message;
}
static int krait_rust_at(const char* name) {
    for (size_t i = 0; krait_rust_functions[i].name; i++) if (strcmp(krait_rust_functions[i].name, name) == 0) return krait_rust_functions[i].at;
    return 0;
}
/* A panic in the function `name`. */
__attribute__((noreturn)) void krait_rust_fail(const char* name, const char* text, int64_t len) {
    krait_fail("rust", name, krait_rust_text(text, len), krait_rust_at(name));
}
/* The same when nothing may go on, so `attempt` does not see it. */
__attribute__((noreturn)) void krait_rust_stop(const char* name, const char* text, int64_t len) {
    KRAIT_IN_ORDER();
    krait_report("rust", name, krait_rust_text(text, len), krait_rust_at(name));
    KRAIT_EXIT(KRAIT_ERROR_EXIT);
    exit(KRAIT_ERROR_EXIT);
}
void krait_rust_begin(void);
__attribute__((constructor)) static void krait_rust_start(void) { krait_rust_begin(); }
