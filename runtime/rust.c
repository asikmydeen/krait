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
/* The place of the declaration at `at` comes with every error, so there it is left out. */
static const char* krait_rust_text(const char* text, int64_t len, int at) {
    char place[600];
    int64_t n = snprintf(place, sizeof place, " (%s:%d)", krait_files[krait_sites[at].file], krait_sites[at].line);
    if (n < (int64_t)sizeof place && n < len && memcmp(text + len - n, place, (size_t)n) == 0) len -= n;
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
    int at = krait_rust_at(name);
    krait_fail("rust", name, krait_rust_text(text, len, at), at);
}
/* The same when nothing may go on, so `attempt` does not see it. */
__attribute__((noreturn)) void krait_rust_stop(const char* name, const char* text, int64_t len) {
    KRAIT_IN_ORDER();
    int at = krait_rust_at(name);
    krait_report("rust", name, krait_rust_text(text, len, at), at);
    KRAIT_EXIT(KRAIT_ERROR_EXIT);
    exit(KRAIT_ERROR_EXIT);
}
void krait_rust_begin(void);
__attribute__((constructor)) static void krait_rust_start(void) { krait_rust_begin(); }

/* ---- Futures: see `wait` in `glue.rs`. A task that waits for one is woken like one that
   waits for another thread. */
#ifdef KRAIT_TASKS
bool krait_rust_here(void** to) {
    krait_loop* l = krait_loop_get();
    krait_poll_open(l);
    to[0] = l;
    to[1] = l->now;
    return true;
}
void krait_rust_ring(void* const* to) { krait_task_call((krait_loop*)to[0], (krait_task*)to[1]); }
/* Gives way until the waker of the future calls, which it does not before `state` says that
   someone waits. False when the task has to stop. */
bool krait_rust_rest(unsigned char* state) {
    krait_loop* l = krait_here;
    krait_task* me = l->now;
    unsigned char polled = KRAIT_BELL_POLLED;
    if ((!me->doomed || me->ending) && __atomic_compare_exchange_n(state, &polled, KRAIT_BELL_WAITS, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
        unsigned char* outer = me->bell;
        me->bell = state;
        krait_task_answer(l);
        me->bell = outer;
    }
    return !me->doomed || me->ending;
}
void krait_rust_stopped(void) { krait_task_mind(krait_here); }
#else
bool krait_rust_here(void** to) { (void)to; return false; }
void krait_rust_ring(void* const* to) { (void)to; }
bool krait_rust_rest(unsigned char* state) { (void)state; return true; }
void krait_rust_stopped(void) {}
#endif
