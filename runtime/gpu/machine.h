// Records: state, parent, place in the parent for the result, 1 if the parent
// waits for nothing else, then the words of the frame.
#define SAANRU_GPU_REC(id) (&c->rec[(id) * (SAANRU_GPU_FRAME + 4u)])

// Takes `n` free records at once, and gives the place of the first in the ring.
// The one request that does not fit completely says where it began.
SAANRU_GPU_FN bool saanru_gpu_reserve(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u n, SAANRU_GPU_THR saanru_gpu_u *at) {
    saanru_gpu_u a = saanru_gpu_add(&c->ctl[SAANRU_GPU_AHEAD], n);
    saanru_gpu_i left = (saanru_gpu_i)(saanru_gpu_load(&c->ctl[SAANRU_GPU_ALIMIT]) - a);
    if (left >= (saanru_gpu_i)n) {
        *at = a;
        return true;
    }
    if (left >= 0) saanru_gpu_store(&c->ctl[SAANRU_GPU_ACROSS], a);
    return false;
}
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_record(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u at) {
    saanru_gpu_u id = c->ring[at & c->z.mask];
    return id ? id - 1 : at & c->z.mask;  // 0: never used before
}
SAANRU_GPU_FN void saanru_gpu_release(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u id) { c->ring[saanru_gpu_add(&c->ctl[SAANRU_GPU_FTAIL], 1u) & c->z.mask] = id + 1; }
SAANRU_GPU_FN void saanru_gpu_ready(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u id) { c->queue[saanru_gpu_add(&c->ctl[SAANRU_GPU_QTAIL], 1u) & c->z.mask] = id; }

// Turns the stack of a lane into records, so that every lane can take a part.
// The lane is about to start function `pc`, whose arguments lie above `sp`.
// Changes nothing if there are not enough records.
SAANRU_GPU_FN bool saanru_gpu_spill(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u pc, saanru_gpu_u sp, saanru_gpu_u parent, saanru_gpu_u slot) {
    saanru_gpu_u need = 1, at = 0;
    for (saanru_gpu_u p = sp; p;) {
        saanru_gpu_u st = SAANRU_GPU_S(p - 1) - SAANRU_GPU_RETS, site = saanru_gpu_ret_site[st];
        need += saanru_gpu_site_children[site] - saanru_gpu_ret_child[st];
        p -= saanru_gpu_site_size[site];
    }
    if (!saanru_gpu_reserve(c, need, &at)) return false;
    saanru_gpu_u top = saanru_gpu_record(c, at++), last = top;
    SAANRU_GPU_DEV saanru_gpu_u *r = SAANRU_GPU_REC(top);
    r[0] = SAANRU_GPU_FNS + pc;
    for (saanru_gpu_u i = 0; i < saanru_gpu_args[pc]; ++i) r[4 + i] = SAANRU_GPU_S(sp + i);
    while (sp) {
        saanru_gpu_u st = SAANRU_GPU_S(sp - 1) - SAANRU_GPU_RETS, site = saanru_gpu_ret_site[st], now = saanru_gpu_ret_child[st];
        saanru_gpu_u size = saanru_gpu_site_size[site], n = saanru_gpu_site_children[site], first = saanru_gpu_site_first[site];
        saanru_gpu_u base = sp - size, id = saanru_gpu_record(c, at++);
        SAANRU_GPU_DEV saanru_gpu_u *last_r = SAANRU_GPU_REC(last);
        last_r[1] = id;
        last_r[2] = saanru_gpu_child_result[first + now];
        last_r[3] = now + 1 == n;
        SAANRU_GPU_DEV saanru_gpu_u *p = SAANRU_GPU_REC(id);
        p[0] = SAANRU_GPU_JOINS + site;
        for (saanru_gpu_u i = 0; i < size; ++i) p[4 + i] = SAANRU_GPU_S(base + i);
        saanru_gpu_store(&c->pend[id], n - now);
        for (saanru_gpu_u j = now + 1; j < n; ++j) {
            saanru_gpu_u t = saanru_gpu_record(c, at++), f = saanru_gpu_child_fn[first + j], from = base + saanru_gpu_child_args[first + j];
            SAANRU_GPU_DEV saanru_gpu_u *q = SAANRU_GPU_REC(t);
            q[0] = SAANRU_GPU_FNS + f;
            q[1] = id;
            q[2] = saanru_gpu_child_result[first + j];
            q[3] = 0;
            for (saanru_gpu_u i = 0; i < saanru_gpu_args[f]; ++i) q[4 + i] = SAANRU_GPU_S(from + i);
            saanru_gpu_ready(c, t);
        }
        last = id;
        sp = base;
    }
    SAANRU_GPU_DEV saanru_gpu_u *b = SAANRU_GPU_REC(last);
    b[1] = parent;
    b[2] = slot & 0x7fffffffu;
    b[3] = slot >> 31;
    saanru_gpu_ready(c, top);
    return true;
}

SAANRU_GPU_FN saanru_gpu_u saanru_gpu_words(saanru_gpu_u state) {
    return state < SAANRU_GPU_JOINS ? saanru_gpu_args[state - SAANRU_GPU_FNS] : saanru_gpu_site_size[state - SAANRU_GPU_JOINS];
}

// What a lane keeps from one epoch to the next: the space it has for values,
// and the function it was about to start.
#define SAANRU_GPU_KEEP(i) c->spare[(i) * c->z.lanes + c->lane]

SAANRU_GPU_FN void saanru_gpu_sleep(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u pc, saanru_gpu_u sp, saanru_gpu_u parent, saanru_gpu_u slot, saanru_gpu_u open) {
    SAANRU_GPU_KEEP(2) = SAANRU_GPU_FNS + pc + 1;
    SAANRU_GPU_KEEP(3) = sp;
    SAANRU_GPU_KEEP(4) = parent;
    SAANRU_GPU_KEEP(5) = slot;
    SAANRU_GPU_KEEP(6) = open;
    saanru_gpu_add(&c->ctl[SAANRU_GPU_ASLEEP], 1u);
}
SAANRU_GPU_FN void saanru_gpu_leave(SAANRU_GPU_THR saanru_gpu_cx *c) {
    if (c->bad) saanru_gpu_store(&c->ctl[SAANRU_GPU_STOP], c->bad);
    if (SAANRU_GPU_USES_HEAP) {
        SAANRU_GPU_KEEP(0) = c->hp;
        SAANRU_GPU_KEEP(1) = c->hend;
    }
}
SAANRU_GPU_FN void saanru_gpu_enter(SAANRU_GPU_THR saanru_gpu_cx *c) {
    c->bad = 0;
    if (SAANRU_GPU_USES_HEAP) {
        c->hp = SAANRU_GPU_KEEP(0);
        c->hend = SAANRU_GPU_KEEP(1);
    }
}

// Between two epochs, with nothing else running.
SAANRU_GPU_FN void saanru_gpu_turn(SAANRU_GPU_DEV saanru_gpu_atomic *ctl, saanru_gpu_u lanes) {
    saanru_gpu_u head = saanru_gpu_load(&ctl[SAANRU_GPU_QHEAD]), limit = saanru_gpu_load(&ctl[SAANRU_GPU_QLIMIT]), tail = saanru_gpu_load(&ctl[SAANRU_GPU_QTAIL]);
    if ((saanru_gpu_i)(head - limit) > 0) head = limit;
    saanru_gpu_store(&ctl[SAANRU_GPU_QHEAD], head);
    saanru_gpu_store(&ctl[SAANRU_GPU_QLIMIT], tail);
    if ((saanru_gpu_i)(saanru_gpu_load(&ctl[SAANRU_GPU_AHEAD]) - saanru_gpu_load(&ctl[SAANRU_GPU_ALIMIT])) > 0) saanru_gpu_store(&ctl[SAANRU_GPU_AHEAD], saanru_gpu_load(&ctl[SAANRU_GPU_ACROSS]));
    saanru_gpu_store(&ctl[SAANRU_GPU_ALIMIT], saanru_gpu_load(&ctl[SAANRU_GPU_FTAIL]));
    saanru_gpu_store(&ctl[SAANRU_GPU_IDLE_LANES], 0u);
    saanru_gpu_store(&ctl[SAANRU_GPU_STILL_STUCK], saanru_gpu_load(&ctl[SAANRU_GPU_STUCK]));
    saanru_gpu_store(&ctl[SAANRU_GPU_STUCK], 0u);
    // A lane splits its stack once others are idle, after some steps of its
    // own. More of them if splitting did not make more tasks.
    saanru_gpu_u n = tail - head, before = saanru_gpu_load(&ctl[SAANRU_GPU_BEFORE]), patience = saanru_gpu_load(&ctl[SAANRU_GPU_PATIENCE]);
    if (n >= lanes) patience = 64;
    else if (n >= 2 * before) patience = 16;
    else if (patience < 512) patience *= 2;
    saanru_gpu_store(&ctl[SAANRU_GPU_PATIENCE], patience);
    saanru_gpu_store(&ctl[SAANRU_GPU_BEFORE], n);
    if (n + saanru_gpu_load(&ctl[SAANRU_GPU_ASLEEP])) saanru_gpu_add(&ctl[SAANRU_GPU_EPOCHS], 1u);
}
