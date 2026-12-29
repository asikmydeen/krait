/* Planes in one space (`transform-style: preserve-3d`), for draw.c: from the farthest to the nearest, and where two go through
   each other, one of them in two parts. This is a tree of planes (BSP): one plane is chosen, and each other one is behind it, in front
   of it, or cut by it. It is chosen so that it cuts as few as can be, so nothing is cut that needs no cut. Whoever is looked at is far
   away here: places are those on the screen, after the perspective, and z is how near they are, in points. */
enum { SPACE_END, SPACE_BEGIN, SPACE_PLANE, SPACE_FLAT };        /* the last one is a plane where z is 0, whatever is in it */
/* What is less than this in front of a plane is on it: boxes have whole pixels, so the edges of a cube do not meet exactly. */
#define PL_NEAR 1.0f
/* Two planes that are as close as this are one, and what is said later is above the other. */
#define PL_SAME 0.02f
enum { PL_CORNERS = 5 + MOST_CUTS, PL_TRIED = 16, PL_MOST = 4096 };
typedef struct {
    size_t from, to;                                    /* its part of `pl_ops` */
    bool is_flat;                                       /* it can have many operations. Another one has a layer, and maybe the glass behind it */
    int n;
    kw_v4 at[PL_CORNERS];                               /* its corners on the screen */
    kw_m4 matrix;                                       /* from it to there, in pixels of what is around */
    kw_cut_of cut;
} pl_plane;
static pl_plane* pl_all;
static size_t pl_count, pl_room;
static kw_op* pl_ops;                                   /* those of all planes, as they were drawn */
static size_t pl_op_room;
typedef struct { int layer; size_t ops, planes; } pl_space;
static pl_space* pl_spaces;                             /* those that have begun: one can be within a plane of another */
static size_t pl_space_count, pl_space_room;
typedef struct { size_t at; bool is_flat; } pl_start;
static pl_start* pl_starts;                             /* where in the operations each of their planes begins */
static size_t pl_start_count, pl_start_room;

static float pl_dot(kw_v4 a, kw_v4 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }

/* Its corners as they are seen, without what is behind the eye. */
static void pl_place(pl_plane* p, kw_v4 box) {
    kw_v4 all[4];
    for (int i = 0; i < 4; i++) all[i] = kw_times(&p->matrix, (kw_v4){ i == 1 || i == 2 ? box.z : box.x, i >= 2 ? box.w : box.y, 0, 1 });
    p->n = 0;
    for (int i = 0; i < 4; i++) {
        kw_v4 a = all[i], b = all[(i + 1) % 4];
        const float least = 0.01f;
        if (a.w >= least) p->at[p->n++] = (kw_v4){ a.x / a.w, a.y / a.w, a.z / a.w, 1 };
        if ((a.w >= least) == (b.w >= least)) continue;
        float t = (least - a.w) / (b.w - a.w);
        p->at[p->n++] = (kw_v4){ (a.x + (b.x - a.x) * t) / least, (a.y + (b.y - a.y) * t) / least, (a.z + (b.z - a.z) * t) / least, 1 };
    }
}

/* The plane itself: how far a point is in front of it is what `pl_far` says. False for one that is seen from its edge. */
static bool pl_face(const pl_plane* p, kw_v4* face) {
    kw_v4 sum = kw_nothing, middle = kw_nothing;
    for (int i = 0; i < p->n; i++) {
        kw_v4 a = p->at[i], b = p->at[(i + 1) % p->n];
        sum.x += (a.y - b.y) * (a.z + b.z);
        sum.y += (a.z - b.z) * (a.x + b.x);
        sum.z += (a.x - b.x) * (a.y + b.y);
        middle.x += a.x; middle.y += a.y; middle.z += a.z;
    }
    float length = sqrtf(pl_dot(sum, sum)), k = sum.z < 0 ? -1 / length : 1 / length;
    if (!(length > 1e-3f) || fabsf(sum.z) < length * 1e-3f) return false;
    *face = (kw_v4){ sum.x * k, sum.y * k, sum.z * k, 0 };
    face->w = pl_dot(*face, middle) / (float)p->n;
    return true;
}
static float pl_far(kw_v4 face, kw_v4 at) { return pl_dot(face, at) - face.w; }

/* Where `p` is: 1 in front of the plane, -1 behind it, 0 on it, or 2 for both sides. */
static int pl_side(kw_v4 face, const pl_plane* p) {
    float least = 1e9f, most = -1e9f, sum = 0;
    for (int i = 0; i < p->n; i++) { float d = pl_far(face, p->at[i]); least = fminf(least, d); most = fmaxf(most, d); sum += d; }
    if (least < -PL_NEAR && most > PL_NEAR) return 2;
    if (least >= -PL_NEAR && most <= PL_NEAR) return sum > PL_SAME * (float)p->n ? 1 : sum < -PL_SAME * (float)p->n ? -1 : 0;
    return most > PL_NEAR ? 1 : -1;
}

/* What is in a flat plane becomes a layer, since only that can be cut. Glass can be, too, and has to see what is behind it. */
static void pl_wrap(pl_plane* p) {
    if (!p->is_flat) return;
    p->is_flat = false;
    size_t from = p->from + (pl_ops[p->from].kind == OP_GLASS);
    if (from == p->to) return;
    int i = kw_new_layer();
    kw_layer_of* l = &kw_layers[i];
    l->around = kw_in;
    l->opacity = 1;
    l->px = kw_px;
    l->clip = kw_clip;
    for (size_t k = from; k < p->to; k++) {
        l->ops.all = kw_grown(l->ops.all, l->ops.count, &l->ops.room, sizeof *l->ops.all);
        l->ops.all[l->ops.count++] = pl_ops[k];
        if (pl_ops[k].kind == OP_LAYER) kw_layers[pl_ops[k].at].uses++;
    }
    l->box = l->drawn = kw_wider(kw_drawn_box(&l->ops), 0);
    pl_ops[from] = (kw_op){ .kind = OP_LAYER, .at = (size_t)i, .count = 1 };
    p->to = from + 1;
}

/* Leaves in plane `i` what is behind `face`, and returns a new one with what is in front. */
static int pl_split(int i, kw_v4 face) {
    pl_wrap(&pl_all[i]);
    pl_all = kw_grown(pl_all, pl_count, &pl_room, sizeof *pl_all);
    pl_plane *p = &pl_all[i], was = *p, *q = &pl_all[pl_count];
    *q = was;
    p->n = q->n = 0;
    for (int k = 0; k < was.n; k++) {
        kw_v4 a = was.at[k], b = was.at[(k + 1) % was.n];
        float x = pl_far(face, a), y = pl_far(face, b);
        if (x >= 0) q->at[q->n++] = a;
        if (x <= 0) p->at[p->n++] = a;
        if ((x < 0 && y > 0) || (x > 0 && y < 0)) {
            float t = x / (x - y);
            q->at[q->n++] = p->at[p->n++] = (kw_v4){ a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, a.z + (b.z - a.z) * t, 1 };
        }
    }
    /* The same line within the plane: for `x`, `y` there, what is in front has more than 0. */
    const kw_v4* m = was.matrix.columns;
    kw_v4 line = { pl_dot(face, m[0]) - face.w * m[0].w, pl_dot(face, m[1]) - face.w * m[1].w, pl_dot(face, m[3]) - face.w * m[3].w, 1 };
    q->cut.lines[q->cut.count++] = line;
    line.w = -1;
    p->cut.lines[p->cut.count++] = line;
    return (int)pl_count++;
}

/* A plane is drawn: its operations go to the layer that is around it. */
static void pl_draw(kw_ops* to, const pl_plane* p) {
    size_t cut = 0;
    if (p->cut.count) {
        kw_cuts = kw_grown(kw_cuts, kw_cut_count, &kw_cut_room, sizeof *kw_cuts);
        kw_cuts[kw_cut_count++] = p->cut;
        cut = kw_cut_count;
    }
    for (size_t k = p->from; k < p->to; k++) {
        kw_op o = pl_ops[k], *last = to->count ? &to->all[to->count - 1] : NULL;
        if (cut) o.cut = cut;
        if (o.kind == OP_DRAW && last && last->kind == OP_DRAW && last->at + last->count == o.at) { last->count += o.count; continue; }
        if (o.kind == OP_LAYER) kw_layers[o.at].uses++;
        to->all = kw_grown(to->all, to->count, &to->room, sizeof *to->all);
        to->all[to->count++] = o;
    }
}

/* Draws the planes in `list`, which it may change, from the farthest on. */
static void pl_sort(kw_ops* to, int* list, int n) {
    while (n > 0) {
        /* The first one that cuts no other, or else the one that cuts the fewest. */
        int best = -1, least = n;
        kw_v4 face = kw_nothing;
        for (int i = 0; i < n && i < PL_TRIED && least; i++) {
            kw_v4 f;
            int cuts = 0;
            if (!pl_face(&pl_all[list[i]], &f)) continue;
            for (int k = 0; k < n && cuts < least; k++) cuts += k != i && pl_side(f, &pl_all[list[k]]) == 2;
            if (cuts < least) { best = i; least = cuts; face = f; }
        }
        if (best < 0) { for (int i = 0; i < n; i++) pl_draw(to, &pl_all[list[i]]); return; }
        int *part = malloc((size_t)n * 2 * sizeof *part), behind = 0, same = 0, front = 0;
        if (!part) abort();
        /* Those behind are in the first half, those on it wait in `list`, and those in front are in the second half. */
        for (int i = 0; i < n; i++) {
            int one = list[i], side = i == best ? 0 : pl_side(face, &pl_all[one]);
            if (side == 2) {
                if (pl_all[one].cut.count < MOST_CUTS && pl_count < PL_MOST) { part[n + front++] = pl_split(one, face); side = -1; }
                else {
                    float sum = 0;
                    for (int k = 0; k < pl_all[one].n; k++) sum += pl_far(face, pl_all[one].at[k]);
                    side = sum > 0 ? 1 : -1;
                }
            }
            if (side < 0) part[behind++] = one; else if (side > 0) part[n + front++] = one; else list[same++] = one;
        }
        pl_sort(to, part, behind);
        for (int i = 0; i < same; i++) pl_draw(to, &pl_all[list[i]]);
        /* What is in front goes on here. That is less than there was. */
        memcpy(list, part + n, (size_t)front * sizeof *list);
        n = front;
        free(part);
    }
}

/* The planes from here on are in one space, until its end. What a plane has is drawn after it was said. */
void kw_space(int64_t what) {
    kw_layer_of* l = &kw_layers[kw_in];
    if (what == SPACE_BEGIN) {
        pl_spaces = kw_grown(pl_spaces, pl_space_count, &pl_space_room, sizeof *pl_spaces);
        pl_spaces[pl_space_count++] = (pl_space){ kw_in, l->ops.count, pl_start_count };
        return;
    }
    if (what == SPACE_PLANE || what == SPACE_FLAT) {
        pl_starts = kw_grown(pl_starts, pl_start_count, &pl_start_room, sizeof *pl_starts);
        pl_starts[pl_start_count++] = (pl_start){ l->ops.count, what == SPACE_FLAT };
        l->mark = l->ops.count;
        return;
    }
    pl_space s = pl_spaces[--pl_space_count];
    size_t count = l->ops.count - s.ops, planes = pl_start_count - s.planes;
    const pl_start* starts = pl_starts + s.planes;
    pl_start_count = s.planes;
    l->mark = l->ops.count;
    if (planes < 2 || !count) return;
    while (pl_op_room < count) pl_ops = kw_grown(pl_ops, pl_op_room, &pl_op_room, sizeof *pl_ops);
    memcpy(pl_ops, l->ops.all + s.ops, count * sizeof *pl_ops);
    pl_count = 0;
    bool is_deep = false;
    for (size_t i = 0; i < planes; i++) {
        size_t from = starts[i].at - s.ops, to = i + 1 < planes ? starts[i + 1].at - s.ops : count;
        if (from == to) continue;
        pl_all = kw_grown(pl_all, pl_count, &pl_room, sizeof *pl_all);
        pl_plane* p = &pl_all[pl_count];
        *p = (pl_plane){ .from = from, .to = to, .is_flat = starts[i].is_flat, .matrix = kw_identity };
        /* A pane of glass is where the layer after it is. */
        const kw_op* last = &pl_ops[to - 1];
        kw_v4 box;
        if (p->is_flat) box = kw_drawn_box(&(kw_ops){ pl_ops + from, to - from, 0 });
        else if (last->kind == OP_LAYER) {
            const kw_layer_of* in = &kw_layers[last->at];
            double k = in->px / l->px;
            p->matrix = in->matrix;
            box = (kw_v4){ (float)(in->drawn.x / k), (float)(in->drawn.y / k), (float)(in->drawn.z / k), (float)(in->drawn.w / k) };
            for (int c = 0; c < 2; c++) for (int r = 0; r < 4; r++) kw_each(&p->matrix.columns[c])[r] *= (float)k;
        } else {
            p->matrix = kw_panes[last->at].matrix;
            box = kw_panes[last->at].box;
        }
        is_deep |= !p->is_flat;
        pl_place(p, box);
        if (p->n) pl_count++;
    }
    /* Without any depth it is as it was. */
    if (!is_deep || pl_count < 2) return;
    int* list = malloc(pl_count * sizeof *list);
    if (!list) abort();
    int n = (int)pl_count;
    for (int i = 0; i < n; i++) list[i] = i;
    for (size_t k = 0; k < count; k++) if (pl_ops[k].kind == OP_LAYER) kw_layers[pl_ops[k].at].uses = 0;
    kw_ops to = l->ops;
    to.count = s.ops;
    int in = kw_in;
    pl_sort(&to, list, n);
    /* The layers can be elsewhere in memory by now. */
    kw_layers[in].ops = to;
    kw_layers[in].mark = to.count;
    free(list);
}
