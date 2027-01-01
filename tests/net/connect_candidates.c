/* Included by connect_candidates.py after the generated Saanru runtime. The public
   connect function runs normally, with a simulated address list, clock and transport. An address
   refuses at once if `after` is -1, or so many ns after each start if it is lower, and else it answers then. */
#include <assert.h>
enum { ANSWERS = 100 };
static struct addrinfo answers[ANSWERS];
static struct sockaddr_in addresses[ANSWERS];
static saanru_net fake[ANSWERS];
static int64_t now, after[ANSWERS], ready_at[ANSWERS], cancel_at;
static int tried, starts, open_count, peak, answer_count;

static int index_of(saanru_watch* w) {
    return w->fd - 100;
}
static int64_t sim_now(void) { return now; }
static bool sim_find(saanru_net_place* p, const char* doing) {
    (void)doing;
    p->all = answers;
    return true;
}
static void sim_freeaddrinfo(struct addrinfo* addresses) {
    assert(addresses == answers);
}
static saanru_net* sim_start(const struct sockaddr* to, socklen_t size, int* error) {
    (void)size;
    int i = ((const struct sockaddr_in*)to)->sin_port;
    assert(i <= tried && i < answer_count && fake[i].watch.fd < 0);
    if (i == tried) tried++;
    starts++;
    if (after[i] == -1) { *error = ECONNREFUSED; return NULL; }
    ++open_count;
    if (open_count > peak) peak = open_count;
    ready_at[i] = now + (after[i] < 0 ? -after[i] : after[i]);
    fake[i].watch.fd = 100 + i;
    *error = after[i] ? EINPROGRESS : 0;
    return &fake[i];
}
static int sim_connected(saanru_net* s) {
    int i = index_of(&s->watch);
    assert(ready_at[i] <= now);
    return after[i] < 0 ? ECONNREFUSED : 0;
}
static void sim_register(saanru_loop* l, saanru_watch* w, bool write) {
    assert(l && write && index_of(w) >= 0 && index_of(w) < tried);
}
static void sim_free(saanru_net* s) {
    assert(s->watch.fd >= 100 && !s->watch.connecting);
    s->watch.fd = -1;
    open_count--;
}
static void sim_timer(saanru_loop* l, saanru_task* t, int64_t until) {
    assert(t == l->now);
    t->until = until;
}
static void sim_park(saanru_loop* l) {
    saanru_task* me = l->now;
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
    cancelled = saanru_loop_get()->now->doomed;
    saanru_loop_get()->now->doomed = false;
}

static void reset(int count) {
    answer_count = count;
    tried = starts = peak = 0;
    cancelled = false;
    cancel_at = 0;
    now = 1000000;
    assert(!open_count);
    for (int i = 0; i < count; i++) {
        fake[i] = (saanru_net){0};
        fake[i].watch.fd = -1;
        addresses[i].sin_port = i;
        answers[i].ai_addr = (struct sockaddr*)&addresses[i];
        answers[i].ai_addrlen = sizeof addresses[i];
        answers[i].ai_next = i+1 < count ? &answers[i+1] : NULL;
        after[i] = INT64_C(20000000000);
    }
}
static void try(int winner, int attempts, int64_t elapsed, int64_t ms) {
    saanru_net* s = saanru_net_connect((saanru_str){"example:1",9}, ms);
    assert(tried == attempts && tried <= answer_count);
    assert(now == 1000000 + elapsed && peak <= 4);
    assert(open_count == (winner >= 0));
    if (s) { assert(winner >= 0 && s == &fake[winner]); sim_free(s); }
    else assert(winner == -1);
}
/* Whatever the addresses do: one that answers is found if there is time for it. */
static void random_case(unsigned seed) {
    srand(seed);
    int count = 1 + rand() % (seed % 3 ? 9 : 40);
    int64_t ms = seed % 5 == 0 ? -1 : 20 + rand() % (rand() % 2 ? 1000 : 120000);
    reset(count);
    int64_t soonest = INT64_MAX;
    bool silent = false;
    for (int i = 0; i < count; i++) {
        int64_t t = (int64_t)(1 + rand() % (rand() % 2 ? 300 : 20000)) * 1000000;
        switch (rand() % 6) {
        case 0: case 1: after[i] = -1; break;
        case 2: after[i] = -t; break;
        case 3: after[i] = t; if (t < soonest) soonest = t; break;
        default: after[i] = INT64_C(4000000000000000000); silent = true;
        }
    }
    if (silent && soonest == INT64_MAX) ms = saanru_max_i(ms, 20);     /* or it would never end */
    saanru_net* s = saanru_net_connect((saanru_str){"example:1",9}, ms);
    int64_t took = now - 1000000, most = ms * 1000000;
    assert(peak <= 4 && open_count == (s != NULL) && (ms < 0 || took <= most));
    if (s) { assert(after[s - fake] >= 0 && fake[s - fake].watch.fd >= 0 && ready_at[s - fake] == now); sim_free(s); }
    /* The first round, and then others of which each is twice as long as the one before. */
    int64_t enough = count * INT64_C(250000000) + 2 * ((count + 2) / 3 + 1) * saanru_max_i(soonest == INT64_MAX ? 0 : soonest, 750000000);
    if (soonest != INT64_MAX && (ms < 0 || most >= enough)) {
        if (!s) printf("seed %u: %d addresses, one answers after %lld ms, %lld ms are not enough\n", seed, count, (long long)(soonest / 1000000), (long long)ms);
        assert(s);
    }
    if (soonest == INT64_MAX) assert(!s && (!silent || took == most));
    /* It tries again, and not all the time. */
    assert(starts <= count * 12);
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
    /* The second one gives way to the fifth, which refuses, and gets another chance. */
    reset(5);
    after[0] = -1100000000;
    after[1] = 800000000;
    after[2] = -620000000;
    after[3] = -400000000;
    after[4] = -1;
    try(1, 5, 1800000000, 30000);
    assert(starts == 6);
    /* So does one that needs longer than any has in the first round, among others that say nothing. */
    reset(9);
    after[6] = INT64_C(3000000000);
    saanru_net* s = saanru_net_connect((saanru_str){"example:1",9}, 60000);
    assert(s == &fake[6] && now < 1000000 + INT64_C(20000000000) && peak == 4);
    sim_free(s);
    for (unsigned seed = 0; seed < 200000; seed++) random_case(seed);
    return 0;
}
