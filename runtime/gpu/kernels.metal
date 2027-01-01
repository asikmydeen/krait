
kernel void saanru_gpu_run_lanes(device saanru_gpu_atomic *ctl [[buffer(0)]], device saanru_gpu_u *queue [[buffer(1)]],
                         device saanru_gpu_u *ring [[buffer(2)]], device saanru_gpu_u *rec [[buffer(3)]],
                         device saanru_gpu_atomic *pend [[buffer(4)]], device saanru_gpu_u *stack [[buffer(5)]],
                         device saanru_gpu_u *heap [[buffer(6)]], device saanru_gpu_u *spare [[buffer(7)]],
                         device saanru_gpu_u *out [[buffer(8)]], constant saanru_gpu_sizes &z [[buffer(9)]],
                         uint lane [[thread_position_in_grid]]) {
    saanru_gpu_cx c;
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
    saanru_gpu_lane(&c);
}
kernel void saanru_gpu_next_epoch(device saanru_gpu_atomic *ctl [[buffer(0)]], constant saanru_gpu_sizes &z [[buffer(9)]]) {
    saanru_gpu_turn(ctl, z.lanes);
}
