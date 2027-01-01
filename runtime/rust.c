/* What functions of Rust need of Saanru: see `glue.rs`. */
void* saanru_rust_alloc(int64_t bytes) { return saanru_hdr_alloc(bytes); }
void saanru_rust_keep(void* env) { if (env) SAANRU_RC_INC((saanru_hdr*)env); }
void saanru_rust_let_go(void* env, void (*drop)(void*)) { if (env && SAANRU_RC_DEC((saanru_hdr*)env)) drop(env); }
void saanru_rust_own(void* owners) { SAANRU_RC_INC((saanru_hdr*)owners - 1); }
void saanru_rust_disown(void* owners, void* value, void (*drop)(void*)) {
    saanru_hdr* h = (saanru_hdr*)owners - 1;
    if (SAANRU_RC_DEC(h)) { drop(value); saanru_free(h); }
}
void saanru_rust_print(const void* text, size_t len) { fwrite(text, 1, len, stdout); }
/* The place of the declaration at `at` comes with every error, so there it is left out. */
static char* saanru_rust_text(const char* text, int64_t len, int at) {
    char place[600];
    int64_t n = snprintf(place, sizeof place, " (%s:%d)", saanru_files[SAANRU_SITE(at).file], SAANRU_SITE(at).line);
    if (n < (int64_t)sizeof place && n < len && memcmp(text + len - n, place, (size_t)n) == 0) len -= n;
    char* message = (char*)malloc((size_t)len + 1);
    if (!message) saanru_no_memory();
    for (int64_t i = 0; i < len; i++) message[i] = text[i] ? text[i] : ' ';
    message[len] = 0;
    return message;
}
static int saanru_rust_at(const char* name) {
    for (size_t i = 0; saanru_rust_functions[i].name; i++) if (strcmp(saanru_rust_functions[i].name, name) == 0) return saanru_rust_functions[i].at;
    return 0;
}
#ifdef SAANRU_UNWINDS
/* What went wrong in a function of Rust, or in one of Saanru that Rust called. No error may jump
   over what Rust has on the stack, so it comes up again as soon as that is gone. The first one
   counts, whatever became of it in Rust. Until then other tasks can call Rust as well. */
typedef struct saanru_rust_wrong {
    struct saanru_rust_wrong* next;
    const saanru_task* whose;
    const char *kind, *fn;
    char* text;                     /* NULL if the task has to stop */
    int at;
} saanru_rust_wrong;
static _Thread_local saanru_rust_wrong* saanru_rust_noted;
static int saanru_rust_wrongs; /* how many there are, of all threads */
/* The place of the one that this task has, or that of the next. */
static saanru_rust_wrong** saanru_rust_mine(void) {
    const saanru_task* me = saanru_here ? saanru_here->now : NULL;
    saanru_rust_wrong** at = &saanru_rust_noted;
    while (*at && (*at)->whose != me) at = &(*at)->next;
    return at;
}
static void saanru_rust_note(const char* kind, const char* fn, char* text, int at) {
    saanru_rust_wrong** to = saanru_rust_mine();
    if (*to) { free(text); return; }
    saanru_rust_wrong* w = (saanru_rust_wrong*)malloc(sizeof *w);
    if (!w) saanru_no_memory();
    *w = (saanru_rust_wrong){ NULL, saanru_here ? saanru_here->now : NULL, kind, fn, text, at };
    *to = w;
    __atomic_add_fetch(&saanru_rust_wrongs, 1, __ATOMIC_RELAXED);
}
static void saanru_rust_raise(void) {
    saanru_rust_wrong **from = saanru_rust_mine(), *w = *from;
    if (!w) return;
    saanru_rust_wrong it = *w;
    *from = it.next;
    free(w);
    __atomic_sub_fetch(&saanru_rust_wrongs, 1, __ATOMIC_RELAXED);
    if (it.text) saanru_fail_with(it.kind, it.fn, it.text, it.at);
    saanru_task_mind(saanru_here);
}
/* After each call of a function of Rust. */
#define SAANRU_RUST_WENT() (__builtin_expect(__atomic_load_n(&saanru_rust_wrongs, __ATOMIC_RELAXED) != 0, 0) ? saanru_rust_raise() : (void)0)
/* A panic in the function `name`. */
void saanru_rust_failed(const char* name, const char* text, int64_t len) {
    int at = saanru_rust_at(name);
    saanru_rust_note("rust", name, saanru_rust_text(text, len, at), at);
}
/* A future will not be ready, because the task that waits for it has to stop. */
void saanru_rust_stopped(void) { saanru_rust_note("task", NULL, NULL, 0); }
/* Calls a function of Saanru for Rust: false after a run-time error that does not end the program. */
static void saanru_rust_visited(void* run, void* frame) { ((void (*)(void*))run)(frame); }
bool saanru_rust_visit(void (*run)(void*), void* frame) {
    saanru_task* t = saanru_here ? saanru_here->now : NULL;
    if (!t || !t->guarded) { run(frame); return true; }
    if (saanru_task_visit(t, saanru_rust_visited, (void*)run, frame)) return true;
    saanru_rust_note(t->kind, t->fn, t->error, t->at);
    t->error = NULL;
    return false;
}
#else
/* An error that ends the program does so at once. */
#define SAANRU_RUST_WENT() ((void)0)
void saanru_rust_failed(const char* name, const char* text, int64_t len) {
    int at = saanru_rust_at(name);
    saanru_fail_with("rust", name, saanru_rust_text(text, len, at), at);
}
void saanru_rust_stopped(void) {}
#endif
/* The same as `saanru_rust_failed` when nothing may go on, so `attempt` does not see it. */
__attribute__((noreturn)) void saanru_rust_stop(const char* name, const char* text, int64_t len) {
    SAANRU_IN_ORDER();
    int at = saanru_rust_at(name);
    saanru_report("rust", name, saanru_rust_text(text, len, at), at);
    SAANRU_EXIT(SAANRU_ERROR_EXIT);
    exit(SAANRU_ERROR_EXIT);
}
void saanru_rust_begin(void);
__attribute__((constructor)) static void saanru_rust_start(void) { saanru_rust_begin(); }

/* ---- Futures: see `wait` in `glue.rs`. A task that waits for one is woken like one that
   waits for another thread. */
#ifdef SAANRU_TASKS
bool saanru_rust_here(void** to) {
    saanru_loop* l = saanru_loop_get();
    saanru_poll_open(l);
    to[0] = l;
    to[1] = l->now;
    return true;
}
void saanru_rust_ring(void* const* to) { saanru_task_call((saanru_loop*)to[0], (saanru_task*)to[1]); }
/* Gives way until the waker of the future calls, which it does not before `state` says that
   someone waits. False when the task has to stop. */
bool saanru_rust_rest(unsigned char* state) {
    saanru_loop* l = saanru_here;
    saanru_task* me = l->now;
    unsigned char polled = SAANRU_BELL_POLLED;
    if ((!me->doomed || me->ending) && __atomic_compare_exchange_n(state, &polled, SAANRU_BELL_WAITS, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
        unsigned char* outer = me->bell;
        me->bell = state;
        saanru_task_answer(l);
        me->bell = outer;
    }
    return !me->doomed || me->ending;
}
#else
bool saanru_rust_here(void** to) { (void)to; return false; }
void saanru_rust_ring(void* const* to) { (void)to; }
bool saanru_rust_rest(unsigned char* state) { (void)state; return true; }
#endif
