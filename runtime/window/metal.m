/* What draws on the Mac: Metal, into a layer that the view of the window has. */
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#include <stdatomic.h>

/* What is a `kw_shape`, a `kw_stop_of` and a `kw_put` in shared.h has other names here. */
static NSString* const mt_shader = @"\n\
#include <metal_stdlib>\n\
using namespace metal;\n\
struct Shape { float4 box, radius, color, clip, clip_radius, widths, more, uv, from; float4 sides[4]; };\n\
struct Stop { float4 color, place; };\n\
struct Out { float4 at [[position]]; float2 p; float2 uv; uint i [[flat]]; };\n\
vertex Out kw_vertex(uint v [[vertex_id]], uint i [[instance_id]], constant Shape* shapes [[buffer(0)]], constant float4& view [[buffer(1)]]) {\n\
  constant Shape& s = shapes[i]; float2 c = float2(v & 1, v >> 1); float out = s.more.y;\n\
  float2 lo = s.box.xy - out, hi = s.box.xy + s.box.zw + out;\n\
  lo = max(lo, s.clip.xy); hi = max(min(hi, s.clip.zw), lo);\n\
  float2 p = mix(lo, hi, c); Out o; o.p = p; o.i = i;\n\
  o.uv = mix(s.uv.xy, s.uv.zw, (p - s.box.xy) / max(s.box.zw, 1e-4));\n\
  o.at = float4((p - view.xy) / view.zw * float2(2, -2) + float2(-1, 1), 0, 1); return o; }\n\
static float edge(float2 p, float2 half_size, float4 r) {\n\
  float2 q = p; float k = q.x < 0 ? (q.y < 0 ? r.x : r.w) : (q.y < 0 ? r.y : r.z);\n\
  float2 d = abs(q) - half_size + k; return min(max(d.x, d.y), 0.0) + length(max(d, 0.0)) - k; }\n\
static float cover(float d) { return saturate(0.5 - d); }\n\
static float4 above(float4 a, float4 b) { return a + b * (1 - a.a); }\n\
static float4 ready(float4 c) { return float4(c.rgb * c.a, c.a); }\n\
/* A mixed color of a gradient: 1 is OKLab, 2 OKLCH and 3 HSL. */\n\
static float4 shown_as(float4 g, float hue, int space) {\n\
  if (g.a <= 0) return 0; float3 c = g.rgb / g.a, x;\n\
  if (space == 3) { float3 k = fract((float3(0, 8, 4) + hue / 30) / 12) * 12; x = c.y - c.x * min(c.y, 1 - c.y) * clamp(min(k - 3, 9 - k), -1.0, 1.0); }\n\
  else {\n\
    if (space == 2) c = float3(c.x, c.y * cos(hue * M_PI_F / 180), c.y * sin(hue * M_PI_F / 180));\n\
    float3 l = float3(dot(c, float3(1, 0.3963377774, 0.2158037573)), dot(c, float3(1, -0.1055613458, -0.0638541728)), dot(c, float3(1, -0.0894841775, -1.2914855480))); l = l * l * l;\n\
    x = float3(dot(l, float3(4.0767416621, -3.3077115913, 0.2309699292)), dot(l, float3(-1.2684380046, 2.6097574011, -0.3413193965)), dot(l, float3(-0.0041960863, -0.7034186147, 1.7076147010)));\n\
    x = select(1.055 * pow(max(x, 0.0), float3(1 / 2.4)) - 0.055, 12.92 * x, x <= 0.0031308); }\n\
  return float4(saturate(x) * g.a, g.a); }\n\
/* What `kw_has_rare` in shared.h is about. */\n\
constant bool has_rare [[function_constant(0)]];\n\
/* Where `p` is in the tile of a background that it is on, and how much of it that covers. No line is between two that touch. */\n\
static float tiled(constant Shape& s, float2 p, thread float2& q) {\n\
  float2 size = s.sides[1].zw, by = s.sides[2].xy; q = p - s.sides[1].xy; q -= select(float2(0), by * floor(q / max(by, 1e-3)), by > 0);\n\
  float2 m = select(saturate(min(q, size - q) + 0.5), float2(1), by == size); return m.x * m.y; }\n\
static float4 rare_gradient(constant Shape& s, constant Stop* stops, float2 q) {\n\
  int kind = int(s.more.x); float4 w = s.widths; float part = 1;\n\
  if (s.from.w > 0) { part = tiled(s, q + s.box.xy + s.box.zw / 2, q); q -= s.sides[1].zw / 2; }\n\
  if (any(w > 0)) { float2 size = max(s.box.zw - float2(w.w + w.y, w.x + w.z), 1e-3); q -= size * floor((q - float2(w.w - w.y, w.x - w.z) / 2) / size + 0.5); }\n\
  float t = kind == 5 ? dot(q, s.uv.xy) + s.uv.z : kind == 6 ? length((q - s.uv.xy) / s.uv.zw) : fract(atan2(q.x - s.uv.x, s.uv.y - q.y) / (2 * M_PI_F) - s.uv.z);\n\
  int n = int(s.more.w), space = int(s.from.z); constant Stop* c = stops + int(s.from.x); float4 g = ready(c[0].color); float hue = c[0].place.y;\n\
  if (s.from.y > 0) { float a = c[0].place.x, by = c[n - 1].place.x - a; t = a + fract((t - a) / by) * by; }\n\
  for (int k = 1; k < n; k++) { float a = c[k - 1].place.x, b = c[k].place.x, f = t >= b ? 1.0 : saturate((t - a) / max(b - a, 1e-5)) * step(a, t); g = mix(g, ready(c[k].color), f); hue = mix(hue, c[k].place.y, f); }\n\
  return (space > 0 ? shown_as(g, hue, space) : g) * part; }\n\
/* How much of a pixel is in the shape of a `clip-path`: 1 is a box with corners, 2 an ellipse and 3 a polygon, whose corners are where others have the colors of a gradient. */\n\
static float round_edge(float2 p, float2 c, float2 r) { float2 q = (p - c) / max(r, 1e-4); return (dot(q, q) - 1) / max(2 * length(q / max(r, 1e-4)), 1e-6); }\n\
static bool in_lines(constant Stop* c, int n, bool is_odd, float2 p) {\n\
  int turns = 0;\n\
  for (int i = 0; i < n; i++) { float2 a = c[i].place.xy, b = c[i + 1 < n ? i + 1 : 0].place.xy, e = b - a, q = p - a; float side = e.x * q.y - q.x * e.y;\n\
    if (a.y <= p.y && b.y > p.y && side > 0) turns++; else if (a.y > p.y && b.y <= p.y && side < 0) turns--; }\n\
  return is_odd ? (turns & 1) != 0 : turns != 0; }\n\
static float masked(constant Shape& s, constant Stop* stops, float2 p) {\n\
  int kind = int(s.from.z); float4 v = s.uv;\n\
  if (kind == 2) return all(v.zw > 0) ? cover(round_edge(p, v.xy, v.zw)) : 0;\n\
  if (kind == 1) { if (any(v.zw <= v.xy)) return 0; float2 d = max(v.xy - p, p - v.zw); float e = max(d.x, d.y);\n\
    for (int k = 0; k < 4; k++) { float2 r = float2(s.widths[k], s.sides[0][k]), to = float2(k == 0 || k == 3 ? -1 : 1, k < 2 ? -1 : 1), c = select(v.zw - r, v.xy + r, to < 0);\n\
      if (all(r > 0) && all((p - c) * to > 0)) e = max(e, round_edge(p, c, r)); }\n\
    return cover(e); }\n\
  constant Stop* c = stops + int(s.from.x); int n = int(s.more.w); float near = 1e9; bool is_odd = s.from.y > 0;\n\
  for (int i = 0; i < n; i++) { float2 a = c[i].place.xy, e = c[i + 1 < n ? i + 1 : 0].place.xy - a, q = p - a; near = min(near, length(q - e * saturate(dot(q, e) / max(dot(e, e), 1e-6)))); }\n\
  if (near > 0.75) return in_lines(c, n, is_odd, p) ? 1 : 0;\n\
  /* A line can have the inside on both sides, so near one it is 16 places in the pixel that say how much is in it. */\n\
  int within = 0; for (int k = 0; k < 16; k++) within += in_lines(c, n, is_odd, p + (float2(k & 3, k >> 2) - 1.5) / 4) ? 1 : 0;\n\
  return float(within) / 16; }\n\
static float ramp(float x) { float t = 1 / (1 + 0.3275911 * abs(x)); float e = 1 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-x * x); return x < 0 ? -e : e; }\n\
static float blurred(float2 p, float2 h, float4 r, float sigma) {\n\
  if (sigma < 0.25) return cover(edge(p, h, r));\n\
  /* Along y only where the box is, so that no line begins or ends there with a step. */\n\
  float a = clamp(-3 * sigma, p.y - h.y, p.y + h.y), b = clamp(3 * sigma, p.y - h.y, p.y + h.y); const int N = 12; float each = (b - a) / N, sum = 0;\n\
  for (int k = 0; k < N; k++) {\n\
    float t = a + (k + 0.5) * each, y = p.y - t; float g = exp(-0.5 * t * t / (sigma * sigma)) * each / (sigma * 2.50662827);\n\
    float kl = y < 0 ? r.x : r.w, kr = y < 0 ? r.y : r.z;\n\
    float dl = max(abs(y) - (h.y - kl), 0.0), dr = max(abs(y) - (h.y - kr), 0.0);\n\
    float left = -h.x + (kl - sqrt(max(kl * kl - dl * dl, 0.0))), right = h.x - (kr - sqrt(max(kr * kr - dr * dr, 0.0)));\n\
    sum += g * 0.5 * (ramp((right - p.x) / (sigma * 1.41421356)) - ramp((left - p.x) / (sigma * 1.41421356)));\n\
  } return sum; }\n\
fragment float4 kw_fragment(Out in [[stage_in]], constant Shape* shapes [[buffer(0)]], constant Stop* stops [[buffer(1)]], texture2d<float> gray [[texture(0)]], texture2d<float> picture [[texture(1)]], texture2d<float> photo [[texture(2)]]) {\n\
  constant Shape& s = shapes[in.i]; constexpr sampler near(filter::nearest);\n\
  int kind = int(s.more.x); float2 p = in.p - s.box.xy - s.box.zw / 2, h = s.box.zw / 2;\n\
  float2 mid = (s.clip.xy + s.clip.zw) / 2; float shown = any(s.clip_radius > 0) ? cover(edge(in.p - mid, (s.clip.zw - s.clip.xy) / 2, s.clip_radius)) : 1;\n\
  float4 out = 0;\n\
  if (kind == 3) out = ready(s.color) * gray.sample(near, in.uv).r;\n\
  else if (kind == 7) { float2 a = s.uv.xy, b = s.uv.zw - a, q = in.p - a; out = ready(s.color) * cover(length(q - b * saturate(dot(q, b) / max(dot(b, b), 1e-4))) - s.more.z); }\n\
  else if (kind == 4) out = picture.sample(near, in.uv) * s.color.a;\n\
  else if (kind == 20) { constexpr sampler soft(filter::linear, mip_filter::linear); float4 b = s.sides[0]; out = photo.sample(soft, in.uv) * s.color.a * cover(edge(in.p - b.xy - b.zw / 2, b.zw / 2, s.radius)); }\n\
  else if (kind == 9) {\n\
    /* In a canvas: with exact edges, wherever they are. */\n\
    int how = int(s.from.y), n = int(s.more.w); float whole;\n\
    if (how == 2) whole = photo.sample(near, in.uv).r;\n\
    else {\n\
      float2 q = float2(dot(p, s.uv.xy), dot(p, float2(-s.uv.y, s.uv.x))), r = s.uv.zw;\n\
      if (how == 0) { float2 c = saturate(min(q + 0.5, r) - max(q - 0.5, -r)); whole = c.x * c.y; }\n\
      else { float d = edge(q, r, float4(s.radius.x)); whole = max(cover(d) - cover(2 * min(r.x, r.y) + d), 0.0); } }\n\
    float4 fill = ready(s.color);\n\
    if (n > 0) {\n\
      float4 m = s.sides[0]; float2 g = float2(m.x * p.x + m.z * p.y, m.y * p.x + m.w * p.y) + s.sides[1].xy; float t = s.more.z > 1 ? length(g) : g.x; constant Stop* c = stops + int(s.from.x); fill = ready(c[0].color);\n\
      for (int k = 1; k < n; k++) { float a = c[k - 1].place.x, b = c[k].place.x; fill = mix(fill, ready(c[k].color), t >= b ? 1.0 : saturate((t - a) / max(b - a, 1e-5)) * step(a, t)); } }\n\
    out = fill * whole; }\n\
  else if (has_rare && kind == 21) { constexpr sampler soft(filter::linear, mip_filter::linear); float2 q, size = s.sides[1].zw; float part = tiled(s, in.p, q); out = photo.sample(soft, q / size, gradient2d(float2(1 / size.x, 0), float2(0, 1 / size.y))) * s.color.a * part * cover(edge(p, h, s.radius)); }\n\
  else if (has_rare && kind == 22) out = float4(masked(s, stops, in.p));\n\
  else if (kind == 1) { float2 c = float2(s.uv.x, s.uv.y); out = ready(s.color) * blurred(p - c, h + s.uv.z, max(s.radius + (s.uv.z > 0 ? select(float4(0), float4(s.uv.z), s.radius > 0) : float4(s.uv.z)), 0.0), s.more.z) * (1 - cover(edge(p, h, s.radius))); }\n\
  else if (kind == 2) { float2 c = float2(s.uv.x, s.uv.y); out = ready(s.color) * (1 - blurred(p - c, max(h - s.uv.z, 0.0), max(s.radius - s.uv.z, 0.0), s.more.z)) * cover(edge(p, h, s.radius)); }\n\
  else {\n\
    float whole = cover(edge(p, h, s.radius)); float4 fill = ready(s.color);\n\
    float4 w = s.widths;\n\
    if (kind >= 5) {\n\
      float4 g;\n\
      if (has_rare) g = rare_gradient(s, stops, p);\n\
      else {\n\
        float t = kind == 5 ? dot(p, s.uv.xy) + s.uv.z : length((p - s.uv.xy) / s.uv.zw); int n = int(s.more.w); constant Stop* c = stops + int(s.from.x); g = ready(c[0].color);\n\
        for (int k = 1; k < n; k++) { float a = c[k - 1].place.x, b = c[k].place.x; g = mix(g, ready(c[k].color), t >= b ? 1.0 : saturate((t - a) / max(b - a, 1e-5)) * step(a, t)); } }\n\
      fill = above(g, fill); }\n\
    if (any(w > 0)) {\n\
      float2 lo = -h + w.wx, hi = h - w.yz; float2 c = (lo + hi) / 2;\n\
      float4 r = max(s.radius - float4(max(w.x, w.w), max(w.x, w.y), max(w.z, w.y), max(w.z, w.w)), 0.0);\n\
      float inner = all(hi > lo) ? cover(edge(p - c, (hi - lo) / 2, r)) : 0;\n\
      float4 far = float4(p.y + h.y, h.x - p.x, h.y - p.y, p.x + h.x) / max(w, 1e-4); far = select(far, float4(1e9), w <= 0);\n\
      int side = 0; for (int k = 1; k < 4; k++) if (far[k] < far[side]) side = k;\n\
      fill = above(ready(s.sides[side]) * (1 - inner), fill); }\n\
    out = fill * whole; }\n\
  return out * shown; }\n\
struct Filter { float4 what, color; };\n\
struct Put { float4x4 matrix; float4 box, uv, view, clip, clip_radius, more, radius, last; Filter filters[8]; float4 cuts[8]; };\n\
struct PutOut { float4 at [[position]]; float2 q; float2 uv; };\n\
struct Mixed { float4 color [[color(0), index(0)]]; float4 cover [[color(0), index(1)]]; };\n\
static float4 filtered(float4 c, constant Filter* f, int n) {\n\
  if (n == 0) return c; float3 x = c.a > 0 ? c.rgb / c.a : float3(0); float a = c.a;\n\
  for (int k = 0; k < n; k++) {\n\
    float v = f[k].what.y; float gray = dot(x, float3(0.2126, 0.7152, 0.0722));\n\
    switch (int(f[k].what.x)) {\n\
    case 2: x *= v; break;\n\
    case 3: x = (x - 0.5) * v + 0.5; break;\n\
    case 4: x = mix(x, float3(gray), saturate(v)); break;\n\
    case 5: { float s = sin(v * M_PI_F / 180), o = cos(v * M_PI_F / 180);\n\
      x = float3(dot(x, float3(0.213 + o * 0.787 - s * 0.213, 0.715 - o * 0.715 - s * 0.715, 0.072 - o * 0.072 + s * 0.928)),\n\
        dot(x, float3(0.213 - o * 0.213 + s * 0.143, 0.715 + o * 0.285 + s * 0.140, 0.072 - o * 0.072 - s * 0.283)),\n\
        dot(x, float3(0.213 - o * 0.213 - s * 0.787, 0.715 - o * 0.715 + s * 0.715, 0.072 + o * 0.928 + s * 0.072))); break; }\n\
    case 6: x = mix(x, 1 - x, saturate(v)); break;\n\
    case 7: x = mix(float3(dot(x, float3(0.213, 0.715, 0.072))), x, v); break;\n\
    case 8: { float t = 1 - saturate(v);\n\
      x = float3(dot(x, float3(0.393 + 0.607 * t, 0.769 - 0.769 * t, 0.189 - 0.189 * t)), dot(x, float3(0.349 - 0.349 * t, 0.686 + 0.314 * t, 0.168 - 0.168 * t)), dot(x, float3(0.272 - 0.272 * t, 0.534 - 0.534 * t, 0.131 + 0.869 * t))); break; }\n\
    case 9: a *= saturate(v); break;\n\
    }\n\
    x = saturate(x); }\n\
  return float4(x * a, a); }\n\
vertex PutOut kw_put_vertex(uint v [[vertex_id]], constant Put& s [[buffer(0)]]) {\n\
  float2 c = float2(v & 1, v >> 1), q = mix(s.box.xy, s.box.zw, c); float4 r = s.matrix * float4(q, 0, 1);\n\
  PutOut o; o.q = q; o.uv = mix(s.uv.xy, s.uv.zw, c); float2 t = (r.xy - s.view.xy * r.w) / s.view.zw;\n\
  o.at = float4(t.x * 2 - r.w, r.w - t.y * 2, 0, r.w); return o; }\n\
static float clipped(constant Put& s, float2 p) {\n\
  float2 mid = (s.clip.xy + s.clip.zw) / 2, h = (s.clip.zw - s.clip.xy) / 2; if (any(s.clip_radius > 0)) return cover(edge(p - mid, h, s.clip_radius)); return all(abs(p - mid) <= h) ? 1 : 0; }\n\
/* How much is left of a plane in 3D that others cut. The part that is behind is drawn first, and has just as much at the line that both\n\
   together are what the plane is without a cut, where `a` is how much of it covers what is behind it. */\n\
static float left(constant Put& s, float2 q, float a) {\n\
  float all = 1;\n\
  for (int k = 0; k < 8 && s.cuts[k].w != 0; k++) {\n\
    float d = dot(s.cuts[k].xy, q) + s.cuts[k].z, c = saturate(d / max(length(float2(dfdx(d), dfdy(d))), 1e-9) + 0.5);\n\
    all *= s.cuts[k].w > 0 ? c : (1 - c) / max(1 - c * a, 1e-4); }\n\
  return all; }\n\
fragment float4 kw_cut_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge);\n\
  float4 c = filtered(t.sample(soft, in.uv), s.filters, int(s.more.y)) * s.more.x * clipped(s, in.at.xy + s.view.xy); return c * left(s, in.q, c.a); }\n\
/* A layer: `more` is its opacity and how many filters there are. */\n\
fragment float4 kw_put_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge);\n\
  return filtered(t.sample(soft, in.uv), s.filters, int(s.more.y)) * s.more.x * clipped(s, in.at.xy + s.view.xy); }\n\
/* What `mix-blend-mode` makes of a layer and what is behind it, by the numbers of `blend_name`. */\n\
static float3 with_light(float3 c, float l) {\n\
  c += l - dot(c, float3(0.3, 0.59, 0.11)); float least = min(c.r, min(c.g, c.b)), most = max(c.r, max(c.g, c.b));\n\
  if (least < 0) c = l + (c - l) * l / max(l - least, 1e-6);\n\
  if (most > 1) c = l + (c - l) * (1 - l) / max(most - l, 1e-6);\n\
  return c; }\n\
static float3 as_colorful(float3 c, float3 from) {\n\
  float least = min(c.r, min(c.g, c.b)), most = max(c.r, max(c.g, c.b)), s = max(from.r, max(from.g, from.b)) - min(from.r, min(from.g, from.b));\n\
  return most > least ? (c - least) * s / (most - least) : float3(0); }\n\
static float blended_one(int mode, float b, float s) {\n\
  switch (mode) {\n\
  case 6: return b <= 0 ? 0.0 : s >= 1 ? 1.0 : min(1.0, b / (1 - s));\n\
  case 7: return b >= 1 ? 1.0 : s <= 0 ? 0.0 : 1 - min(1.0, (1 - b) / s);\n\
  case 8: return s <= 0.5 ? 2 * b * s : 1 - 2 * (1 - b) * (1 - s);\n\
  case 9: return s <= 0.5 ? b - (1 - 2 * s) * b * (1 - b) : b + (2 * s - 1) * ((b <= 0.25 ? ((16 * b - 12) * b + 4) * b : sqrt(b)) - b);\n\
  } return s; }\n\
static float4 blended(int mode, float4 over, float4 behind) {\n\
  if (mode == 16) return min(over + behind, float4(1));\n\
  float3 s = over.a > 0 ? min(over.rgb / over.a, float3(1)) : float3(0), b = behind.a > 0 ? min(behind.rgb / behind.a, float3(1)) : float3(0), c = s; const float3 grays = float3(0.3, 0.59, 0.11);\n\
  switch (mode) {\n\
  case 1: c = b * s; break;\n\
  case 2: c = b + s - b * s; break;\n\
  case 3: c = float3(blended_one(8, s.r, b.r), blended_one(8, s.g, b.g), blended_one(8, s.b, b.b)); break;\n\
  case 4: c = min(b, s); break;\n\
  case 5: c = max(b, s); break;\n\
  case 6: case 7: case 8: case 9: c = float3(blended_one(mode, b.r, s.r), blended_one(mode, b.g, s.g), blended_one(mode, b.b, s.b)); break;\n\
  case 10: c = abs(b - s); break;\n\
  case 11: c = b + s - 2 * b * s; break;\n\
  case 12: c = with_light(as_colorful(s, b), dot(b, grays)); break;\n\
  case 13: c = with_light(as_colorful(b, s), dot(b, grays)); break;\n\
  case 14: c = with_light(s, dot(b, grays)); break;\n\
  case 15: c = with_light(b, dot(s, grays)); break;\n\
  }\n\
  return float4(over.rgb * (1 - behind.a) + behind.rgb * (1 - over.a) + over.a * behind.a * c, over.a + behind.a * (1 - over.a)); }\n\
/* Where the shader sees what is there, or gets a copy of it. */\n\
#ifdef KW_FETCH\n\
fragment float4 kw_blend_fragment(PutOut in [[stage_in]], float4 behind [[color(0)]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge);\n\
#else\n\
fragment float4 kw_blend_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]], texture2d<float> copy [[texture(1)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge); float4 behind = copy.sample(soft, (in.at.xy + s.view.xy - s.last.xy) * s.last.zw);\n\
#endif\n\
  float4 c = filtered(t.sample(soft, in.uv), s.filters, int(s.more.y)) * s.more.x * clipped(s, in.at.xy + s.view.xy);\n\
  return blended(int(s.more.z), c * left(s, in.q, c.a), behind); }\n\
/* Glass: what is behind it, bent at the edge as by a thick pane with a round rim, which also catches some light. */\n\
fragment Mixed kw_glass_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]], texture2d<float> shade [[texture(1)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge);\n\
  float2 mid = (s.box.xy + s.box.zw) / 2, h = (s.box.zw - s.box.xy) / 2, p = in.q - mid; float d = edge(p, h, s.radius), whole = cover(d) * clipped(s, in.at.xy + s.view.xy) * left(s, in.q, 1);\n\
  if (s.last.z > 0) whole *= shade.sample(soft, (in.q - s.box.xy) * s.last.zw).a;\n\
  float2 per = s.uv.zw, uv = (in.at.xy + s.view.xy - s.uv.xy) * per; float4 c; float bend = s.more.z;\n\
  if (bend > 0) {\n\
    float wide = min(bend, min(h.x, h.y)); float k = saturate(1 + d / wide);\n\
    float2 n = float2(edge(p + float2(0.5, 0), h, s.radius) - edge(p - float2(0.5, 0), h, s.radius), edge(p + float2(0, 0.5), h, s.radius) - edge(p - float2(0, 0.5), h, s.radius));\n\
    n = length(n) > 1e-4 ? normalize(n) : float2(0);\n\
    float far = (1 - sqrt(max(1 - k * k, 0.0))) * wide; float2 by = -n * far * per;\n\
    float4 g = t.sample(soft, min(uv + by, s.last.xy)); c = float4(t.sample(soft, min(uv + by * 0.94, s.last.xy)).r, g.g, t.sample(soft, min(uv + by * 1.06, s.last.xy)).b, g.a);\n\
    c = filtered(c, s.filters, int(s.more.y));\n\
    float rim = saturate(1 + d / (1.5 * s.more.w)); float light = dot(n, normalize(float2(-0.6, -0.8)));\n\
    float shine = rim * (0.12 + 0.55 * pow(max(light, 0.0), 1.5) + 0.3 * pow(max(-light, 0.0), 2.0)) + 0.05 * k * k;\n\
    c = c * (1 - shine) + float4(shine);\n\
  } else c = filtered(t.sample(soft, min(uv, s.last.xy)), s.filters, int(s.more.y));\n\
  Mixed o; o.color = c * whole; o.cover = float4(whole); return o; }\n\
/* One picture made from another: `more` is what to do, the direction of a blur in the picture and how wide it is. */\n\
fragment float4 kw_pass_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]], texture2d<float> shade [[texture(1)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge); int what = int(s.more.x); float2 lo = s.clip.xy, hi = s.clip.zw;\n\
  if (what == 0) return filtered(t.sample(soft, clamp(in.uv, lo, hi)), s.filters, int(s.radius.x));\n\
  if (what == 3) return t.sample(soft, clamp(in.uv, lo, hi)) * shade.sample(soft, (in.uv - s.uv.xy) / (s.uv.zw - s.uv.xy) * s.radius.zw).a;\n\
  if (what == 1) {\n\
    float2 by = s.more.yz; float w = s.more.w; float4 sum = t.sample(soft, clamp(in.uv, lo, hi)); float all = 1; int n = int(ceil(w * 3));\n\
    for (int k = 1; k <= n; k += 2) {\n\
      float a = exp(-0.5 * k * k / (w * w)), b = exp(-0.5 * (k + 1) * (k + 1) / (w * w)), g = a + b, o = k + b / g; all += 2 * g;\n\
      sum += g * (t.sample(soft, clamp(in.uv + by * o, lo, hi)) + t.sample(soft, clamp(in.uv - by * o, lo, hi))); }\n\
    return sum / all; }\n\
  float2 q = in.uv - s.more.yz; float a = all(q >= lo) && all(q <= hi) ? shade.sample(soft, s.radius.xy + (q - lo) / max(hi - lo, 1e-6) * s.radius.zw).a : 0; float4 c = s.filters[0].color;\n\
  return above(t.sample(soft, in.uv), float4(c.rgb * c.a, c.a) * a); }\n";

struct gpu_texture { id<MTLTexture> t; int w, h, format; uint64_t number; };

static id<MTLDevice> mt_device;
static id<MTLCommandQueue> mt_queue;
/* Of each window. What has to do with it later holds it. */
@interface MTScreen : NSObject { @public
    int64_t number;                             /* of the window */
    CAMetalLayer* layer;                        /* its size is of the main thread */
    /* With the lock: */
    id<CAMetalDrawable> waiting;                /* the newest frame that the main thread did not show yet */
    int ahead;                                  /* how many frames the screen does not have yet, counted while there are other windows */
    int64_t given;
    /* Only for the main thread: */
    bool has_shown;                             /* the transaction that goes on has a frame of it */
}
@end
@implementation MTScreen
@end
struct gpu_screen { MTScreen* it; };
/* Only for the program: */
static id<MTLRenderPipelineState> mt_shapes, mt_rare_shapes, mt_layers, mt_glass, mt_passes, mt_fine_passes, mt_blends, mt_cuts;
static id<MTLLibrary> mt_library;
static bool mt_can_fetch;                       /* whether a shader sees what is in the pass by now: on GPUs of Apple */
static dispatch_semaphore_t mt_free;            /* how many frames can begin before one is done */
static id<MTLBuffer> mt_shape_buffers[3], mt_stop_buffers[3];
static int mt_turn;                             /* which of these the frame has */
static id<MTLCommandBuffer> mt_commands;
static id<MTLRenderCommandEncoder> mt_encoder;
static id<CAMetalDrawable> mt_drawable;
static gpu_texture mt_screen;                   /* what `gpu_begin` gives */
static bool mt_is_shot;
/* Of the pass: */
static int mt_format;
static bool mt_has_shapes;                      /* what shapes need is set, with this view and this texture for photos */
static kw_v4 mt_view;
static const gpu_texture* mt_photo;

/* The main thread does this next. What it lets go of there goes at once, and not only with the next event of the user. */
static void kw_later(void (^what)(void)) { dispatch_async(dispatch_get_main_queue(), ^{ @autoreleasepool { what(); } }); }

/* ---- For window.m and ios.m, on the main thread. A view has its `layer` already, or gets this one. */
static gpu_screen* mt_open(int64_t number, CAMetalLayer* layer) {
    if (!mt_device) {
        mt_device = MTLCreateSystemDefaultDevice();
        if (!mt_device) { fprintf(stderr, "error: the window needs Metal, which this device does not have\n"); exit(2); }
        mt_queue = [mt_device newCommandQueue];
    }
    gpu_screen* s = calloc(1, sizeof *s);
    if (!s) abort();
    s->it = [MTScreen new];
    s->it->number = number;
    s->it->layer = layer;
    layer.device = mt_device;
    layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
    layer.presentsWithTransaction = YES;
    layer.contentsGravity = kCAGravityTopLeft;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    layer.colorspace = space;
    CGColorSpaceRelease(space);
    return s;
}
static void mt_resize(MTScreen* s, double w, double h, double scale) {
    s->layer.contentsScale = scale;
    s->layer.drawableSize = CGSizeMake(round(w * scale), round(h * scale));
}
/* Shows the newest frame, if nobody did that yet. Of several frames in one transaction the system shows the first and drops
   the others, and what runs in one turn of the main thread is in one transaction. So each has one of its own. Only a frame for a new
   size stays in the one that is there, which brings the window its size. */
static void mt_show_waiting(MTScreen* s, bool is_resized) {
    pthread_mutex_lock(&kw_lock);
    id<CAMetalDrawable> d = s->waiting;
    s->waiting = nil;
    pthread_mutex_unlock(&kw_lock);
    if (!d) return;
    if (s->has_shown) [CATransaction flush];
    [d present];
    s->has_shown = is_resized;
    if (is_resized) kw_later(^{ if (s->has_shown) [CATransaction flush]; s->has_shown = false; });
    else [CATransaction flush];
}
/* The layer goes with its last frame. */
static void gpu_close(gpu_screen* s) {
    @autoreleasepool {
        /* Whoever lets go of the last drawable is told at once that it is not seen, by `mt_seen`, which takes the lock. */
        NS_VALID_UNTIL_END_OF_SCOPE id<CAMetalDrawable> old = nil;
        pthread_mutex_lock(&kw_lock);
        old = s->it->waiting;
        s->it->waiting = nil;
        pthread_mutex_unlock(&kw_lock);
        s->it = nil;
    }
    free(s);
}
/* With several windows none waits for the screen of another. So the next frame of this one begins only when there is a drawable for it, and until then the
   others go on. A window that is covered in that moment is told nothing, so after a while that is over by itself. */
static void mt_seen(MTScreen* s, int64_t given) {
    pthread_mutex_lock(&kw_lock);
    if (given) { if (s->given == given) s->ahead = 0; } else if (s->ahead) s->ahead--;
    bool is_free = s->ahead < 3;
    pthread_mutex_unlock(&kw_lock);
    if (is_free) kw_hold(s->number, false);
}
static bool gpu_is_free(gpu_screen* s) { return true; }     /* `mt_seen` says when */
static void mt_goes(MTScreen* s, id<CAMetalDrawable> d) {
    pthread_mutex_lock(&kw_lock);
    bool has_others = kw_all_count > 1, is_much = has_others && ++s->ahead >= 3;
    int64_t given = ++s->given;
    pthread_mutex_unlock(&kw_lock);
    if (!has_others) return;
    if (is_much) kw_hold(s->number, true);
#if TARGET_OS_SIMULATOR
    /* It does not say when. */
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 60), dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{ mt_seen(s, 0); });
#else
    [d addPresentedHandler:^(id<MTLDrawable> x) { mt_seen(s, 0); }];
#endif
    if (is_much) dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 10), dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{ mt_seen(s, given); });
}

static id<MTLFunction> mt_shape_function(bool has_rare) {
    MTLFunctionConstantValues* with = [MTLFunctionConstantValues new];
    [with setConstantValue:&has_rare type:MTLDataTypeBool atIndex:0];
    NSError* why = nil;
    id<MTLFunction> f = [mt_library newFunctionWithName:@"kw_fragment" constantValues:with error:&why];
    if (!f) { fprintf(stderr, "error: the window cannot draw: %s\n", why.localizedDescription.UTF8String); exit(2); }
    return f;
}
/* On the thread of the program, before it draws. */
static void mt_prepare(void) {
    NSError* why = nil;
    MTLCompileOptions* how = [MTLCompileOptions new];
    /* The simulator of a phone says that it can, and then refuses the shader. */
    mt_can_fetch = [mt_device supportsFamily:MTLGPUFamilyApple1] && !TARGET_OS_SIMULATOR;
    if (mt_can_fetch) how.preprocessorMacros = @{ @"KW_FETCH": @1 };
    id<MTLLibrary> lib = mt_library = [mt_device newLibraryWithSource:mt_shader options:how error:&why];
    if (!lib) { fprintf(stderr, "error: the window cannot draw: %s\n", why.localizedDescription.UTF8String); exit(2); }
    MTLRenderPipelineDescriptor* d = [MTLRenderPipelineDescriptor new];
    d.vertexFunction = [lib newFunctionWithName:@"kw_vertex"];
    d.fragmentFunction = mt_shape_function(false);
    d.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm;
    d.colorAttachments[0].blendingEnabled = YES;
    d.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorOne;
    d.colorAttachments[0].sourceAlphaBlendFactor = MTLBlendFactorOne;
    d.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    d.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    mt_shapes = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.vertexFunction = [lib newFunctionWithName:@"kw_put_vertex"];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_put_fragment"];
    if (mt_shapes) mt_layers = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_glass_fragment"];
    d.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSource1Color;
    d.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSource1Alpha;
    if (mt_layers) mt_glass = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_pass_fragment"];
    d.colorAttachments[0].blendingEnabled = NO;
    if (mt_glass) mt_passes = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA16Float;
    if (mt_passes) mt_fine_passes = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    if (!mt_fine_passes) { fprintf(stderr, "error: the window cannot draw: %s\n", why.localizedDescription.UTF8String); exit(2); }
    mt_free = dispatch_semaphore_create(3);
}
/* For shapes with rare gradients, for a layer with a `mix-blend-mode`, where the shader does all of the blending, and for one that is cut.
   Made when it is needed for the first time. */
enum { MT_RARE, MT_BLEND, MT_CUT };
static id<MTLRenderPipelineState> mt_special(int kind) {
    id<MTLRenderPipelineState> __strong* to = kind == MT_RARE ? &mt_rare_shapes : kind == MT_BLEND ? &mt_blends : &mt_cuts;
    if (*to) return *to;
    NSError* why = nil;
    bool blends = kind == MT_BLEND;
    MTLRenderPipelineDescriptor* d = [MTLRenderPipelineDescriptor new];
    d.vertexFunction = [mt_library newFunctionWithName:kind == MT_RARE ? @"kw_vertex" : @"kw_put_vertex"];
    d.fragmentFunction = kind == MT_RARE ? mt_shape_function(true) : [mt_library newFunctionWithName:blends ? @"kw_blend_fragment" : @"kw_cut_fragment"];
    d.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm;
    d.colorAttachments[0].blendingEnabled = !blends;
    d.colorAttachments[0].destinationRGBBlendFactor = d.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    *to = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    if (!*to) { fprintf(stderr, "error: the window cannot draw: %s\n", why.localizedDescription.UTF8String); exit(2); }
    return *to;
}
static bool gpu_sees_behind(int mode, bool is_cut) { return mt_can_fetch; }

/* ---- Textures. */
static gpu_texture* gpu_texture_new(int w, int h, int format, int use) {
    @autoreleasepool {
        MTLPixelFormat f = format == GPU_FINE ? MTLPixelFormatRGBA16Float : format == GPU_GRAY ? MTLPixelFormatR8Unorm : MTLPixelFormatBGRA8Unorm;
        MTLTextureDescriptor* d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:f width:(NSUInteger)w height:(NSUInteger)h mipmapped:(use & GPU_MIPS) != 0];
        if (use & GPU_TARGET) {
            d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
            d.storageMode = use & GPU_READ ? MTLStorageModeShared : MTLStorageModePrivate;
        }
        id<MTLTexture> t = [mt_device newTextureWithDescriptor:d];
        gpu_texture* g = t ? calloc(1, sizeof *g) : NULL;
        if (!g) return NULL;
        static _Atomic uint64_t number;
        g->t = t;
        g->w = w;
        g->h = h;
        g->format = format;
        g->number = ++number;
        return g;
    }
}
/* A frame that uses it holds it, too. */
static void gpu_texture_free(gpu_texture* t) { t->t = nil; free(t); }
/* The smaller ones come from the first. A phone refuses all work on the GPU while nobody sees the program, so then this waits for somebody. */
static void mt_make_smaller(id<MTLTexture> t) {
    for (int tries = 0; tries < 5; tries++) {
        id<MTLCommandBuffer> commands = [mt_queue commandBuffer];
        id<MTLBlitCommandEncoder> e = [commands blitCommandEncoder];
        [e generateMipmapsForTexture:t];
        [e endEncoding];
        [commands commit];
        [commands waitUntilCompleted];
        if (commands.status != MTLCommandBufferStatusError) return;
        pthread_mutex_lock(&kw_lock);
        while (kw_is_asleep) pthread_cond_wait(&kw_drawn, &kw_lock);
        pthread_mutex_unlock(&kw_lock);
    }
}
static void gpu_texture_fill(gpu_texture* t, int x, int y, int w, int h, const void* pixels, size_t bytes_per_row) {
    @autoreleasepool {
        [t->t replaceRegion:MTLRegionMake2D((NSUInteger)x, (NSUInteger)y, (NSUInteger)w, (NSUInteger)h) mipmapLevel:0 withBytes:pixels bytesPerRow:bytes_per_row];
        if (t->t.mipmapLevelCount > 1) mt_make_smaller(t->t);
    }
}
static void gpu_texture_read(gpu_texture* t, void* pixels, size_t bytes_per_row) {
    [mt_commands waitUntilCompleted];
    [t->t getBytes:pixels bytesPerRow:bytes_per_row fromRegion:MTLRegionMake2D(0, 0, (NSUInteger)t->w, (NSUInteger)t->h) mipmapLevel:0];
}
static int gpu_texture_width(const gpu_texture* t) { return t->w; }
static int gpu_texture_height(const gpu_texture* t) { return t->h; }
static int gpu_texture_format(const gpu_texture* t) { return t->format; }
static size_t gpu_texture_bytes(const gpu_texture* t) { return t->t.allocatedSize; }
static uint64_t gpu_texture_number(const gpu_texture* t) { return t->number; }

/* ---- Frames. */
static void mt_copy(id<MTLBuffer> __strong* to, const void* from, size_t bytes) {
    if (!*to || (*to).length < bytes) *to = [mt_device newBufferWithLength:MAX(bytes, 256) * 2 options:MTLResourceStorageModeShared | MTLResourceCPUCacheModeWriteCombined];
    if (bytes) memcpy((*to).contents, from, bytes);
}
static gpu_texture* gpu_begin(const kw_shape* shapes, size_t shape_count, const kw_stop_of* stops, size_t stop_count, int w, int h, bool is_shot) {
    @autoreleasepool {
        dispatch_semaphore_wait(mt_free, DISPATCH_TIME_FOREVER);
        mt_turn = (mt_turn + 1) % 3;
        mt_copy(&mt_shape_buffers[mt_turn], shapes, shape_count * sizeof *shapes);
        mt_copy(&mt_stop_buffers[mt_turn], stops, stop_count * sizeof *stops);
        mt_is_shot = is_shot;
        mt_drawable = is_shot ? nil : [kw_on->screen->it->layer nextDrawable];
        mt_screen.t = mt_drawable.texture;
        if (is_shot) {
            MTLTextureDescriptor* d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:(NSUInteger)w height:(NSUInteger)h mipmapped:NO];
            d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
            d.storageMode = MTLStorageModeShared;
            mt_screen.t = [mt_device newTextureWithDescriptor:d];
        }
        mt_commands = [mt_queue commandBuffer];
        dispatch_semaphore_t done = mt_free;
        [mt_commands addCompletedHandler:^(id<MTLCommandBuffer> c) {
            if (!is_shot) kw_gpu_took(c.GPUEndTime - c.GPUStartTime);
            dispatch_semaphore_signal(done);
        }];
        if (!mt_screen.t) return NULL;
        mt_screen.w = (int)mt_screen.t.width;
        mt_screen.h = (int)mt_screen.t.height;
        return &mt_screen;
    }
}
static void gpu_pass(gpu_texture* target, int w, int h, const kw_v4* clear) {
    @autoreleasepool {
        MTLRenderPassDescriptor* pass = [MTLRenderPassDescriptor renderPassDescriptor];
        pass.colorAttachments[0].texture = target->t;
        pass.colorAttachments[0].loadAction = clear ? MTLLoadActionClear : MTLLoadActionLoad;
        if (clear) pass.colorAttachments[0].clearColor = MTLClearColorMake(clear->x, clear->y, clear->z, clear->w);
        pass.colorAttachments[0].storeAction = MTLStoreActionStore;
        mt_encoder = [mt_commands renderCommandEncoderWithDescriptor:pass];
        [mt_encoder setViewport:(MTLViewport){ 0, 0, w, h, 0, 1 }];
        mt_format = target->format;
        mt_has_shapes = false;
    }
}
static void gpu_shapes(size_t first, size_t count, const kw_v4* view, gpu_texture* gray, gpu_texture* colors, gpu_texture* photo) {
    @autoreleasepool {
        if (!mt_has_shapes || memcmp(&mt_view, view, sizeof mt_view)) {
            [mt_encoder setRenderPipelineState:kw_has_rare ? mt_special(MT_RARE) : mt_shapes];
            [mt_encoder setVertexBuffer:mt_shape_buffers[mt_turn] offset:0 atIndex:0];
            [mt_encoder setVertexBytes:view length:sizeof *view atIndex:1];
            [mt_encoder setFragmentBuffer:mt_shape_buffers[mt_turn] offset:0 atIndex:0];
            [mt_encoder setFragmentBuffer:mt_stop_buffers[mt_turn] offset:0 atIndex:1];
            [mt_encoder setFragmentTexture:gray->t atIndex:0];
            [mt_encoder setFragmentTexture:colors->t atIndex:1];
            mt_has_shapes = true;
            mt_view = *view;
            mt_photo = NULL;
        }
        if (!photo) photo = colors;
        if (mt_photo != photo) [mt_encoder setFragmentTexture:photo->t atIndex:2];
        mt_photo = photo;
        [mt_encoder drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4 instanceCount:count baseInstance:first];
    }
}
static void gpu_put(int how, const kw_put* s, gpu_texture* from, gpu_texture* shade) {
    @autoreleasepool {
        [mt_encoder setRenderPipelineState:how == PUT_LAYER ? (s->more.z > 0 || s->cuts[0].w != 0 ? mt_special(s->more.z > 0 ? MT_BLEND : MT_CUT) : mt_layers) : how == PUT_GLASS ? mt_glass : mt_format == GPU_FINE ? mt_fine_passes : mt_passes];
        [mt_encoder setVertexBytes:s length:sizeof *s atIndex:0];
        [mt_encoder setFragmentBytes:s length:sizeof *s atIndex:0];
        [mt_encoder setFragmentTexture:from->t atIndex:0];
        if (how != PUT_LAYER || shade) [mt_encoder setFragmentTexture:(shade ? shade : from)->t atIndex:1];
        [mt_encoder drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4];
        mt_has_shapes = false;
    }
}
static void gpu_pass_end(void) {
    @autoreleasepool {
        [mt_encoder endEncoding];
        mt_encoder = nil;
    }
}
static void gpu_end(int64_t size_number) {
    @autoreleasepool {
        [mt_commands commit];
        if (mt_is_shot) return;
        [mt_commands waitUntilScheduled];
        id<CAMetalDrawable> drawable = mt_drawable;
        mt_drawable = nil;
        mt_screen.t = nil;
        MTScreen* s = kw_on->screen->it;
        if (drawable) mt_goes(s, drawable);
        NS_VALID_UNTIL_END_OF_SCOPE id<CAMetalDrawable> old = nil;      /* as in `gpu_close` */
        pthread_mutex_lock(&kw_lock);
        if (drawable) {
            old = s->waiting;
            s->waiting = drawable;
        }
        if (size_number > kw_on->shown_size) {
            kw_on->shown_size = size_number;
            pthread_cond_broadcast(&kw_drawn);
        }
        pthread_mutex_unlock(&kw_lock);
        /* One that waits for a new size shows it with that. If nobody did, it is shown now. */
        if (drawable) kw_later(^{ mt_show_waiting(s, false); });
    }
}
