// What one lane does in one epoch. `open` counts the calls in its stack that
// have not begun and could go to other lanes.
SAANRU_GPU_FN void saanru_gpu_lane(SAANRU_GPU_THR saanru_gpu_cx *c) {
    saanru_gpu_u pc = SAANRU_GPU_NONE, sp = 0, parent = SAANRU_GPU_ROOT, slot = 0, steps = 0, open = 0, rn = 0;
    saanru_gpu_u patience = saanru_gpu_load(&c->ctl[SAANRU_GPU_PATIENCE]);
/*VARS*/
    saanru_gpu_enter(c);
    if (c->z.sleeps && SAANRU_GPU_KEEP(2)) {
        pc = SAANRU_GPU_KEEP(2) - 1;
        sp = SAANRU_GPU_KEEP(3);
        parent = SAANRU_GPU_KEEP(4);
        slot = SAANRU_GPU_KEEP(5);
        open = SAANRU_GPU_KEEP(6);
        SAANRU_GPU_KEEP(2) = 0;
        saanru_gpu_sub(&c->ctl[SAANRU_GPU_ASLEEP], 1u);
    }
    for (;;) {
        if (pc == SAANRU_GPU_NONE) {
            if (steps >= c->z.budget) break;
            saanru_gpu_u q = saanru_gpu_load(&c->ctl[SAANRU_GPU_STOP]) ? saanru_gpu_load(&c->ctl[SAANRU_GPU_QLIMIT]) : saanru_gpu_add(&c->ctl[SAANRU_GPU_QHEAD], 1u);
            if ((saanru_gpu_i)(q - saanru_gpu_load(&c->ctl[SAANRU_GPU_QLIMIT])) >= 0) {
                saanru_gpu_add(&c->ctl[SAANRU_GPU_IDLE_LANES], 1u);
                break;
            }
            saanru_gpu_u id = c->queue[q & c->z.mask];
            SAANRU_GPU_DEV saanru_gpu_u *r = SAANRU_GPU_REC(id);
            pc = r[0];
            parent = r[1];
            slot = r[2] | (r[3] << 31);
            saanru_gpu_u n = saanru_gpu_words(pc);
            for (saanru_gpu_u i = 0; i < n; ++i) SAANRU_GPU_S(i) = r[4 + i];
            sp = pc < SAANRU_GPU_JOINS ? 0u : n;
            open = 0;
            saanru_gpu_release(c, id);
        }
/*STARTS*/
        if (pc < SAANRU_GPU_FNS) {
            ++steps;
            bool full = sp + SAANRU_GPU_FRAME > c->z.stack_words, late = steps >= c->z.budget;
            bool split = open && (steps & 15u) == 0 && steps >= patience && saanru_gpu_load(&c->ctl[SAANRU_GPU_IDLE_LANES]) > c->z.hungry;
            if ((steps & 255u) == 0 && saanru_gpu_load(&c->ctl[SAANRU_GPU_STOP]) != 0) break;
            if (full || late || split) {
/*PACK*/
                bool spilled = (full || split || !c->z.sleeps) && saanru_gpu_spill(c, pc, sp, parent, slot);
                if (!spilled) {
                    // With a full stack it can only wait for free records.
                    if (full) saanru_gpu_add(&c->ctl[SAANRU_GPU_STUCK], 1u);
                    if (c->z.sleeps) saanru_gpu_sleep(c, pc, sp, parent, slot, open);
                    else saanru_gpu_fail(c, SAANRU_GPU_CONTEXT_RECORDS);
                }
                break;
            }
/*ENTRIES*/
        }
/*STATES*/
        if (pc == SAANRU_GPU_BOTTOM) {
            if (parent == SAANRU_GPU_ROOT) {
                /*TO_OUT*/
                saanru_gpu_add(&c->ctl[SAANRU_GPU_DONE], 1u);
                pc = SAANRU_GPU_NONE;
            } else {
                SAANRU_GPU_DEV saanru_gpu_u *r = SAANRU_GPU_REC(parent);
                saanru_gpu_u at = slot & 0x7fffffffu;
                if (slot >> 31) {
                    // Only this result was missing: go on with the parent.
                    saanru_gpu_u n = saanru_gpu_words(r[0]), id = parent;
                    for (saanru_gpu_u i = 0; i < n; ++i) SAANRU_GPU_S(i) = r[4 + i];
                    /*TO_STACK*/
                    pc = r[0];
                    parent = r[1];
                    slot = r[2] | (r[3] << 31);
                    sp = n;
                    open = 0;
                    saanru_gpu_release(c, id);
                } else {
                    /*TO_RECORD*/
                    if (saanru_gpu_sub(&c->pend[parent], 1u) == 1u) saanru_gpu_ready(c, parent);
                    pc = SAANRU_GPU_NONE;
                }
            }
        }
        if (c->bad) break;
    }
    saanru_gpu_leave(c);
}
