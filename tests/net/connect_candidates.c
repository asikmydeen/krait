/* Included by connect_candidates.py after the generated Krait runtime. The public
   connect function runs normally, with a simulated address list, clock and transport. */
#include <assert.h>
enum { ANSWERS = 100 };
static struct addrinfo answers[ANSWERS];
static struct sockaddr_in addresses[ANSWERS];
static krait_net fake[ANSWERS];
static int64_t now, after[ANSWERS], ready_at[ANSWERS], cancel_at;
static int tried, open_count, peak, answer_count;

static int index_of(krait_watch* w) {
    return w->fd - 100;
}
static int64_t sim_now(void) { return now; }
static bool sim_find(krait_net_place* p, const char* doing) {
    (void)doing;
    p->all = answers;
    return true;
}
static void sim_freeaddrinfo(struct addrinfo* addresses) {
    assert(addresses == answers);
}
static krait_net* sim_start(const struct sockaddr* to, socklen_t size, int* error) {
    (void)size;
    int i = ((const struct sockaddr_in*)to)->sin_port;
    assert(i == tried++);
    if (after[i] == -1) { *error = ECONNREFUSED; return NULL; }
    ++open_count;
    if (open_count > peak) peak = open_count;
    ready_at[i] = now + (after[i] < 0 ? -after[i] : after[i]);
    fake[i].watch.fd = 100 + i;
    *error = after[i] ? EINPROGRESS : 0;
    return &fake[i];
}
static int sim_connected(krait_net* s) {
    int i = index_of(&s->watch);
    assert(ready_at[i] <= now);
    return after[i] < 0 ? ECONNREFUSED : 0;
}
static void sim_register(krait_loop* l, krait_watch* w, bool write) {
    assert(l && write && index_of(w) >= 0 && index_of(w) < tried);
}
static void sim_free(krait_net* s) {
    assert(s->watch.fd >= 100 && !s->watch.connecting);
    s->watch.fd = -1;
    open_count--;
}
static void sim_timer(krait_loop* l, krait_task* t, int64_t until) {
    assert(t == l->now);
    t->until = until;
}
static void sim_park(krait_loop* l) {
    krait_task* me = l->now;
    assert(l->watching == 1);
    int64_t due = me->until ? me->until : INT64_MAX;
    for (int i = 0; i < tried; i++)
        if (fake[i].watch.fd >= 0 && ready_at[i] < due) due = ready_at[i];
    if (cancel_at && cancel_at < due) due = cancel_at;
    assert(due > now);
    now = due;
    me->until = 0;
    if (cancel_at == due) me->doomed = true;
    for (int i = 0; i < tried; i++) {
        if (fake[i].watch.fd < 0) continue;
        assert(fake[i].watch.connecting == me);
        if (ready_at[i] == now) fake[i].watch.ready = 2;
    }
}
static bool cancelled;
static void sim_mind(void) {
    cancelled = krait_loop_get()->now->doomed;
    krait_loop_get()->now->doomed = false;
}

static void reset(int count) {
    answer_count = count;
    tried = peak = 0;
    cancelled = false;
    cancel_at = 0;
    now = 1000000;
    assert(!open_count);
    for (int i = 0; i < count; i++) {
        fake[i] = (krait_net){0};
        fake[i].watch.fd = -1;
        addresses[i].sin_port = i;
        answers[i].ai_addr = (struct sockaddr*)&addresses[i];
        answers[i].ai_addrlen = sizeof addresses[i];
        answers[i].ai_next = i+1 < count ? &answers[i+1] : NULL;
        after[i] = INT64_C(20000000000);
    }
}
static void try(int winner, int attempts, int64_t elapsed, int64_t ms) {
    krait_net* s = krait_net_connect((krait_str){"example:1",9}, ms);
    assert(tried == attempts && tried <= answer_count);
    assert(now == 1000000 + elapsed && peak <= 4);
    assert(open_count == (winner >= 0));
    if (s) { assert(winner >= 0 && s == &fake[winner]); sim_free(s); }
    else assert(winner == -1);
}
int main(void) {
    reset(20);
    for (int i = 0; i < 19; i++) after[i] = -1;
    after[19] = 0;
    try(19, 20, 0, 1000);
    reset(2);
    after[0] = -20000000;
    after[1] = 0;
    try(1, 2, 20000000, 1000);
    reset(100);
    after[0] = 160000000;
    try(0, 16, 160000000, 1000);
    reset(20);
    after[19] = 5000000;
    try(19, 20, 955000000, 1000);
    reset(2);
    after[1] = 10000000;
    try(1, 2, 260000000, -1);
    reset(20);
    try(-1, 20, 1000000000, 1000);
    reset(20);
    cancel_at = now + 81000000;
    try(-1, 2, 81000000, 1000);
    assert(cancelled);
    return 0;
}
