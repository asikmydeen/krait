// Records: state, parent, place in the parent for the result, 1 if the parent
// waits for nothing else, then the words of the frame.
#define KG_REC(id) (&c->rec[(id) * (KG_FRAME + 4u)])

// Takes `n` free records at once, and gives the place of the first in the ring.
// The one request that does not fit completely says where it began.
KG_FN bool kg_reserve(KG_THR kg_cx *c, kg_u n, KG_THR kg_u *at) {
    kg_u a = kg_add(&c->ctl[KG_AHEAD], n);
    kg_i left = (kg_i)(kg_load(&c->ctl[KG_ALIMIT]) - a);
    if (left >= (kg_i)n) {
        *at = a;
        return true;
    }
    if (left >= 0) kg_store(&c->ctl[KG_ACROSS], a);
    return false;
}
KG_FN kg_u kg_record(KG_THR kg_cx *c, kg_u at) {
    kg_u id = c->ring[at & c->z.mask];
    return id ? id - 1 : at & c->z.mask;  // 0: never used before
}
KG_FN void kg_release(KG_THR kg_cx *c, kg_u id) { c->ring[kg_add(&c->ctl[KG_FTAIL], 1u) & c->z.mask] = id + 1; }
KG_FN void kg_ready(KG_THR kg_cx *c, kg_u id) { c->queue[kg_add(&c->ctl[KG_QTAIL], 1u) & c->z.mask] = id; }

// Turns the stack of a lane into records, so that every lane can take a part.
// The lane is about to start function `pc`, whose arguments lie above `sp`.
// Changes nothing if there are not enough records.
KG_FN bool kg_spill(KG_THR kg_cx *c, kg_u pc, kg_u sp, kg_u parent, kg_u slot) {
    kg_u need = 1, at = 0;
    for (kg_u p = sp; p;) {
        kg_u st = KG_S(p - 1) - KG_RETS, site = kg_ret_site[st];
        need += kg_site_children[site] - kg_ret_child[st];
        p -= kg_site_size[site];
    }
    if (!kg_reserve(c, need, &at)) return false;
    kg_u top = kg_record(c, at++), last = top;
    KG_DEV kg_u *r = KG_REC(top);
    r[0] = KG_FNS + pc;
    for (kg_u i = 0; i < kg_args[pc]; ++i) r[4 + i] = KG_S(sp + i);
    while (sp) {
        kg_u st = KG_S(sp - 1) - KG_RETS, site = kg_ret_site[st], now = kg_ret_child[st];
        kg_u size = kg_site_size[site], n = kg_site_children[site], first = kg_site_first[site];
        kg_u base = sp - size, id = kg_record(c, at++);
        KG_DEV kg_u *last_r = KG_REC(last);
        last_r[1] = id;
        last_r[2] = kg_child_result[first + now];
        last_r[3] = now + 1 == n;
        KG_DEV kg_u *p = KG_REC(id);
        p[0] = KG_JOINS + site;
        for (kg_u i = 0; i < size; ++i) p[4 + i] = KG_S(base + i);
        kg_store(&c->pend[id], n - now);
        for (kg_u j = now + 1; j < n; ++j) {
            kg_u t = kg_record(c, at++), f = kg_child_fn[first + j], from = base + kg_child_args[first + j];
            KG_DEV kg_u *q = KG_REC(t);
            q[0] = KG_FNS + f;
            q[1] = id;
            q[2] = kg_child_result[first + j];
            q[3] = 0;
            for (kg_u i = 0; i < kg_args[f]; ++i) q[4 + i] = KG_S(from + i);
            kg_ready(c, t);
        }
        last = id;
        sp = base;
    }
    KG_DEV kg_u *b = KG_REC(last);
    b[1] = parent;
    b[2] = slot & 0x7fffffffu;
    b[3] = slot >> 31;
    kg_ready(c, top);
    return true;
}

KG_FN kg_u kg_words(kg_u state) {
    return state < KG_JOINS ? kg_args[state - KG_FNS] : kg_site_size[state - KG_JOINS];
}

// What a lane keeps from one epoch to the next: the space it has for values,
// and the function it was about to start.
#define KG_KEEP(i) c->spare[(i) * c->z.lanes + c->lane]

KG_FN void kg_sleep(KG_THR kg_cx *c, kg_u pc, kg_u sp, kg_u parent, kg_u slot, kg_u open) {
    KG_KEEP(2) = KG_FNS + pc + 1;
    KG_KEEP(3) = sp;
    KG_KEEP(4) = parent;
    KG_KEEP(5) = slot;
    KG_KEEP(6) = open;
    kg_add(&c->ctl[KG_ASLEEP], 1u);
}
KG_FN void kg_leave(KG_THR kg_cx *c) {
    if (c->bad) kg_store(&c->ctl[KG_STOP], c->bad);
    if (KG_USES_HEAP) {
        KG_KEEP(0) = c->hp;
        KG_KEEP(1) = c->hend;
    }
}
KG_FN void kg_enter(KG_THR kg_cx *c) {
    c->bad = 0;
    if (KG_USES_HEAP) {
        c->hp = KG_KEEP(0);
        c->hend = KG_KEEP(1);
    }
}

// Between two epochs, with nothing else running.
KG_FN void kg_turn(KG_DEV kg_atomic *ctl, kg_u lanes) {
    kg_u head = kg_load(&ctl[KG_QHEAD]), limit = kg_load(&ctl[KG_QLIMIT]), tail = kg_load(&ctl[KG_QTAIL]);
    if ((kg_i)(head - limit) > 0) head = limit;
    kg_store(&ctl[KG_QHEAD], head);
    kg_store(&ctl[KG_QLIMIT], tail);
    if ((kg_i)(kg_load(&ctl[KG_AHEAD]) - kg_load(&ctl[KG_ALIMIT])) > 0) kg_store(&ctl[KG_AHEAD], kg_load(&ctl[KG_ACROSS]));
    kg_store(&ctl[KG_ALIMIT], kg_load(&ctl[KG_FTAIL]));
    kg_store(&ctl[KG_IDLE_LANES], 0u);
    kg_store(&ctl[KG_STILL_STUCK], kg_load(&ctl[KG_STUCK]));
    kg_store(&ctl[KG_STUCK], 0u);
    // A lane splits its stack once others are idle, after some steps of its
    // own. More of them if splitting did not make more tasks.
    kg_u n = tail - head, before = kg_load(&ctl[KG_BEFORE]), patience = kg_load(&ctl[KG_PATIENCE]);
    if (n >= lanes) patience = 64;
    else if (n >= 2 * before) patience = 16;
    else if (patience < 512) patience *= 2;
    kg_store(&ctl[KG_PATIENCE], patience);
    kg_store(&ctl[KG_BEFORE], n);
    if (n + kg_load(&ctl[KG_ASLEEP])) kg_add(&ctl[KG_EPOCHS], 1u);
}
