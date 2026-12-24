
kernel void kg_run_lanes(device kg_atomic *ctl [[buffer(0)]], device kg_u *queue [[buffer(1)]],
                         device kg_u *ring [[buffer(2)]], device kg_u *rec [[buffer(3)]],
                         device kg_atomic *pend [[buffer(4)]], device kg_u *stack [[buffer(5)]],
                         device kg_u *heap [[buffer(6)]], device kg_u *spare [[buffer(7)]],
                         device kg_u *out [[buffer(8)]], constant kg_sizes &z [[buffer(9)]],
                         uint lane [[thread_position_in_grid]]) {
    kg_cx c;
    c.ctl = ctl;
    c.queue = queue;
    c.ring = ring;
    c.rec = rec;
    c.pend = pend;
    c.stack = stack;
    c.heap = heap;
    c.spare = spare;
    c.out = out;
    c.z = z;
    c.lane = lane;
    c.bad = 0;
    kg_lane(&c);
}
kernel void kg_next_epoch(device kg_atomic *ctl [[buffer(0)]], constant kg_sizes &z [[buffer(9)]]) {
    kg_turn(ctl, z.lanes);
}
