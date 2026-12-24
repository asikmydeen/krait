// What one lane does in one epoch. `open` counts the calls in its stack that
// have not begun and could go to other lanes.
KG_FN void kg_lane(KG_THR kg_cx *c) {
    kg_u pc = KG_NONE, sp = 0, parent = KG_ROOT, slot = 0, steps = 0, open = 0, rn = 0;
    kg_u patience = kg_load(&c->ctl[KG_PATIENCE]);
/*VARS*/
    kg_enter(c);
    if (c->z.sleeps && KG_KEEP(2)) {
        pc = KG_KEEP(2) - 1;
        sp = KG_KEEP(3);
        parent = KG_KEEP(4);
        slot = KG_KEEP(5);
        open = KG_KEEP(6);
        KG_KEEP(2) = 0;
        kg_sub(&c->ctl[KG_ASLEEP], 1u);
    }
    for (;;) {
        if (pc == KG_NONE) {
            if (steps >= c->z.budget) break;
            kg_u q = kg_load(&c->ctl[KG_STOP]) ? kg_load(&c->ctl[KG_QLIMIT]) : kg_add(&c->ctl[KG_QHEAD], 1u);
            if ((kg_i)(q - kg_load(&c->ctl[KG_QLIMIT])) >= 0) {
                kg_add(&c->ctl[KG_IDLE_LANES], 1u);
                break;
            }
            kg_u id = c->queue[q & c->z.mask];
            KG_DEV kg_u *r = KG_REC(id);
            pc = r[0];
            parent = r[1];
            slot = r[2] | (r[3] << 31);
            kg_u n = kg_words(pc);
            for (kg_u i = 0; i < n; ++i) KG_S(i) = r[4 + i];
            sp = pc < KG_JOINS ? 0u : n;
            open = 0;
            kg_release(c, id);
        }
/*STARTS*/
        if (pc < KG_FNS) {
            ++steps;
            bool full = sp + KG_FRAME > c->z.stack_words, late = steps >= c->z.budget;
            bool split = open && (steps & 15u) == 0 && steps >= patience && kg_load(&c->ctl[KG_IDLE_LANES]) > c->z.hungry;
            if ((steps & 255u) == 0 && kg_load(&c->ctl[KG_STOP]) != 0) break;
            if (full || late || split) {
/*PACK*/
                bool spilled = (full || split || !c->z.sleeps) && kg_spill(c, pc, sp, parent, slot);
                if (!spilled) {
                    // With a full stack it can only wait for free records.
                    if (full) kg_add(&c->ctl[KG_STUCK], 1u);
                    if (c->z.sleeps) kg_sleep(c, pc, sp, parent, slot, open);
                    else kg_fail(c, KG_RECORDS);
                }
                break;
            }
/*ENTRIES*/
        }
/*STATES*/
        if (pc == KG_BOTTOM) {
            if (parent == KG_ROOT) {
                /*TO_OUT*/
                kg_add(&c->ctl[KG_DONE], 1u);
                pc = KG_NONE;
            } else {
                KG_DEV kg_u *r = KG_REC(parent);
                kg_u at = slot & 0x7fffffffu;
                if (slot >> 31) {
                    // Only this result was missing: go on with the parent.
                    kg_u n = kg_words(r[0]), id = parent;
                    for (kg_u i = 0; i < n; ++i) KG_S(i) = r[4 + i];
                    /*TO_STACK*/
                    pc = r[0];
                    parent = r[1];
                    slot = r[2] | (r[3] << 31);
                    sp = n;
                    open = 0;
                    kg_release(c, id);
                } else {
                    /*TO_RECORD*/
                    if (kg_sub(&c->pend[parent], 1u) == 1u) kg_ready(c, parent);
                    pc = KG_NONE;
                }
            }
        }
        if (c->bad) break;
    }
    kg_leave(c);
}
