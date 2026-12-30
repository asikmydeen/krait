#version 450
#extension GL_GOOGLE_include_directive : enable
#include "common.glsl"
layout(set = 0, binding = 0, std430) readonly buffer Shapes { Shape shapes[]; };
layout(set = 0, binding = 1, std430) readonly buffer Stops { Stop stops[]; };
layout(set = 0, binding = 3) uniform sampler near;
layout(set = 0, binding = 5) uniform sampler smaller;
layout(set = 1, binding = 0) uniform texture2D gray;
layout(set = 2, binding = 0) uniform texture2D picture;
layout(set = 3, binding = 0) uniform texture2D photo;
layout(location = 0) in vec2 in_p;
layout(location = 1) in vec2 in_uv;
layout(location = 2) flat in uint in_i;
layout(location = 0) out vec4 color;
/* Not a copy of it, so that each kind reads only what it needs. */
#define S shapes[in_i]

#ifdef RARE
/* A mixed color of a gradient: 1 is OKLab, 2 OKLCH and 3 HSL. */
vec4 shown_as(vec4 g, float hue, int space) {
  if (g.a <= 0) return vec4(0); vec3 c = g.rgb / g.a, x;
  if (space == 3) { vec3 k = fract((vec3(0, 8, 4) + hue / 30) / 12) * 12; x = c.y - c.x * min(c.y, 1 - c.y) * clamp(min(k - 3, 9 - k), -1.0, 1.0); }
  else {
    if (space == 2) c = vec3(c.x, c.y * cos(hue * 3.14159265 / 180), c.y * sin(hue * 3.14159265 / 180));
    vec3 l = vec3(dot(c, vec3(1, 0.3963377774, 0.2158037573)), dot(c, vec3(1, -0.1055613458, -0.0638541728)), dot(c, vec3(1, -0.0894841775, -1.2914855480))); l = l * l * l;
    x = vec3(dot(l, vec3(4.0767416621, -3.3077115913, 0.2309699292)), dot(l, vec3(-1.2684380046, 2.6097574011, -0.3413193965)), dot(l, vec3(-0.0041960863, -0.7034186147, 1.7076147010)));
    x = mix(1.055 * pow(max(x, 0.0), vec3(1 / 2.4)) - 0.055, 12.92 * x, lessThanEqual(x, vec3(0.0031308))); }
  return vec4(saturate(x) * g.a, g.a); }

/* What `kw_has_rare` in shared.h is about. */
/* Where `p` is in the tile of a background that it is on, and how much of it that covers. No line is between two that touch. */
float tiled(vec2 p, out vec2 q) {
  vec4 tile = S.sides[1]; vec2 size = tile.zw, by = S.sides[2].xy; q = p - tile.xy; q -= mix(vec2(0), by * floor(q / max(by, 1e-3)), greaterThan(by, vec2(0)));
  vec2 m = mix(saturate(min(q, size - q) + 0.5), vec2(1), equal(by, size)); return m.x * m.y; }
vec4 rare_gradient(vec2 q) {
  int kind = int(S.more.x); vec4 w = S.widths, box = S.box; float part = 1;
  if (S.from.w > 0) { part = tiled(q + box.xy + box.zw / 2, q); q -= S.sides[1].zw / 2; }
  if (any(greaterThan(w, vec4(0)))) { vec2 size = max(box.zw - vec2(w.w + w.y, w.x + w.z), 1e-3); q -= size * floor((q - vec2(w.w - w.y, w.x - w.z) / 2) / size + 0.5); }
  vec4 uv = S.uv, from = S.from; float t = kind == 5 ? dot(q, uv.xy) + uv.z : kind == 6 ? length((q - uv.xy) / uv.zw) : fract(atan(q.x - uv.x, uv.y - q.y) / 6.28318531 - uv.z);
  int n = int(S.more.w), space = int(from.z), at = int(from.x); vec4 g = ready(stops[at].color); float hue = stops[at].place.y;
  if (from.y > 0) { float a = stops[at].place.x, by = stops[at + n - 1].place.x - a; t = a + fract((t - a) / by) * by; }
  for (int k = 1; k < n; k++) { float a = stops[at + k - 1].place.x, b = stops[at + k].place.x, f = t >= b ? 1.0 : saturate((t - a) / max(b - a, 1e-5)) * step(a, t); g = mix(g, ready(stops[at + k].color), f); hue = mix(hue, stops[at + k].place.y, f); }
  return (space > 0 ? shown_as(g, hue, space) : g) * part; }
/* How much of a pixel is in the shape of a `clip-path`: 1 is a box with corners, 2 an ellipse and 3 a polygon, whose corners are where others have the colors of a gradient. */
float round_edge(vec2 p, vec2 c, vec2 r) { vec2 q = (p - c) / max(r, 1e-4); return (dot(q, q) - 1) / max(2 * length(q / max(r, 1e-4)), 1e-6); }
bool in_lines(vec2 p) {
  int at = int(S.from.x), n = int(S.more.w), turns = 0;
  for (int i = 0; i < n; i++) { vec2 a = stops[at + i].place.xy, b = stops[at + (i + 1 < n ? i + 1 : 0)].place.xy, e = b - a, q = p - a; float side = e.x * q.y - q.x * e.y;
    if (a.y <= p.y && b.y > p.y && side > 0) turns++; else if (a.y > p.y && b.y <= p.y && side < 0) turns--; }
  return S.from.y > 0 ? (turns & 1) != 0 : turns != 0; }
float masked(vec2 p) {
  int kind = int(S.from.z); vec4 v = S.uv;
  if (kind == 2) return all(greaterThan(v.zw, vec2(0))) ? cover(round_edge(p, v.xy, v.zw)) : 0;
  if (kind == 1) { if (any(lessThanEqual(v.zw, v.xy))) return 0; vec2 d = max(v.xy - p, p - v.zw); float e = max(d.x, d.y); vec4 wide = S.widths, high = S.sides[0];
    for (int k = 0; k < 4; k++) { vec2 r = vec2(wide[k], high[k]), to = vec2(k == 0 || k == 3 ? -1 : 1, k < 2 ? -1 : 1), c = mix(v.zw - r, v.xy + r, lessThan(to, vec2(0)));
      if (all(greaterThan(r, vec2(0))) && all(greaterThan((p - c) * to, vec2(0)))) e = max(e, round_edge(p, c, r)); }
    return cover(e); }
  int at = int(S.from.x), n = int(S.more.w); float near = 1e9;
  for (int i = 0; i < n; i++) { vec2 a = stops[at + i].place.xy, e = stops[at + (i + 1 < n ? i + 1 : 0)].place.xy - a, q = p - a; near = min(near, length(q - e * saturate(dot(q, e) / max(dot(e, e), 1e-6)))); }
  if (near > 0.75) return in_lines(p) ? 1 : 0;
  /* A line can have the inside on both sides, so near one it is 16 places in the pixel that say how much is in it. */
  int within = 0; for (int k = 0; k < 16; k++) within += in_lines(p + (vec2(k & 3, k >> 2) - 1.5) / 4) ? 1 : 0;
  return float(within) / 16; }
#endif
float ramp(float x) { float t = 1 / (1 + 0.3275911 * abs(x)); float e = 1 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-x * x); return x < 0 ? -e : e; }
float blurred(vec2 p, vec2 h, vec4 r, float sigma) {
  if (sigma < 0.25) return cover(edge(p, h, r));
  /* Along y only where the box is, so that no line begins or ends there with a step. */
  float a = clamp(-3 * sigma, p.y - h.y, p.y + h.y), b = clamp(3 * sigma, p.y - h.y, p.y + h.y); const int N = 12; float each = (b - a) / N, sum = 0;
  for (int k = 0; k < N; k++) {
    float t = a + (k + 0.5) * each, y = p.y - t; float g = exp(-0.5 * t * t / (sigma * sigma)) * each / (sigma * 2.50662827);
    float kl = y < 0 ? r.x : r.w, kr = y < 0 ? r.y : r.z;
    float dl = max(abs(y) - (h.y - kl), 0.0), dr = max(abs(y) - (h.y - kr), 0.0);
    float left = -h.x + (kl - sqrt(max(kl * kl - dl * dl, 0.0))), right = h.x - (kr - sqrt(max(kr * kr - dr * dr, 0.0)));
    sum += g * 0.5 * (ramp((right - p.x) / (sigma * 1.41421356)) - ramp((left - p.x) / (sigma * 1.41421356)));
  } return sum; }

void main() {
  int kind = int(S.more.x); vec4 box = S.box, clip = S.clip, clip_radius = S.clip_radius; vec2 p = in_p - box.xy - box.zw / 2, h = box.zw / 2;
  vec2 mid = (clip.xy + clip.zw) / 2; float shown = any(greaterThan(clip_radius, vec4(0))) ? cover(edge(in_p - mid, (clip.zw - clip.xy) / 2, clip_radius)) : 1;
  vec4 c = vec4(0);
  if (kind == 3) c = ready(S.color) * textureLod(sampler2D(gray, near), in_uv, 0).r;
  else if (kind == 7) { vec2 a = S.uv.xy, b = S.uv.zw - a, q = in_p - a; c = ready(S.color) * cover(length(q - b * saturate(dot(q, b) / max(dot(b, b), 1e-4))) - S.more.z); }
  else if (kind == 4) c = textureLod(sampler2D(picture, near), in_uv, 0) * S.color.a;
  else if (kind == 20) { vec4 b = S.sides[0]; c = texture(sampler2D(photo, smaller), in_uv) * S.color.a * cover(edge(in_p - b.xy - b.zw / 2, b.zw / 2, S.radius)); }
  else if (kind == 9) {
    /* In a canvas: with exact edges, wherever they are. */
    int how = int(S.from.y), n = int(S.more.w); float whole; vec4 uv = S.uv;
    if (how == 2) whole = textureLod(sampler2D(photo, near), in_uv, 0).r;
    else {
      vec2 q = vec2(dot(p, uv.xy), dot(p, vec2(-uv.y, uv.x))), r = uv.zw;
      if (how == 0) { vec2 o = saturate(min(q + 0.5, r) - max(q - 0.5, -r)); whole = o.x * o.y; }
      else { float d = edge(q, r, vec4(S.radius.x)); whole = max(cover(d) - cover(2 * min(r.x, r.y) + d), 0.0); } }
    vec4 fill = ready(S.color);
    if (n > 0) {
      vec4 m = S.sides[0]; vec2 g = vec2(m.x * p.x + m.z * p.y, m.y * p.x + m.w * p.y) + S.sides[1].xy; float t = S.more.z > 1 ? length(g) : g.x; int at = int(S.from.x); fill = ready(stops[at].color);
      for (int k = 1; k < n; k++) { float a = stops[at + k - 1].place.x, b = stops[at + k].place.x; fill = mix(fill, ready(stops[at + k].color), t >= b ? 1.0 : saturate((t - a) / max(b - a, 1e-5)) * step(a, t)); } }
    c = fill * whole; }
#ifdef RARE
  else if (kind == 21) { vec2 q, size = S.sides[1].zw; float part = tiled(in_p, q); c = textureGrad(sampler2D(photo, smaller), q / size, vec2(1 / size.x, 0), vec2(0, 1 / size.y)) * S.color.a * part * cover(edge(p, h, S.radius)); }
  else if (kind == 22) c = vec4(masked(in_p));
#endif
  else if (kind == 1) { vec4 uv = S.uv, r = S.radius; c = ready(S.color) * blurred(p - uv.xy, h + uv.z, max(r + (uv.z > 0 ? mix(vec4(0), vec4(uv.z), greaterThan(r, vec4(0))) : vec4(uv.z)), 0.0), S.more.z) * (1 - cover(edge(p, h, r))); }
  else if (kind == 2) { vec4 uv = S.uv, r = S.radius; c = ready(S.color) * (1 - blurred(p - uv.xy, max(h - uv.z, 0.0), max(r - uv.z, 0.0), S.more.z)) * cover(edge(p, h, r)); }
  else {
    vec4 radius = S.radius; float whole = cover(edge(p, h, radius)); vec4 fill = ready(S.color);
    vec4 w = S.widths;
    if (kind >= 5) {
#ifdef RARE
      vec4 g = rare_gradient(p);
#else
      vec4 uv = S.uv; float t = kind == 5 ? dot(p, uv.xy) + uv.z : length((p - uv.xy) / uv.zw); int n = int(S.more.w), at = int(S.from.x); vec4 g = ready(stops[at].color);
      for (int k = 1; k < n; k++) { float a = stops[at + k - 1].place.x, b = stops[at + k].place.x; g = mix(g, ready(stops[at + k].color), t >= b ? 1.0 : saturate((t - a) / max(b - a, 1e-5)) * step(a, t)); }
#endif
      fill = above(g, fill); }
    if (any(greaterThan(w, vec4(0)))) {
      vec2 lo = -h + w.wx, hi = h - w.yz; vec2 m = (lo + hi) / 2;
      vec4 r = max(radius - vec4(max(w.x, w.w), max(w.x, w.y), max(w.z, w.y), max(w.z, w.w)), 0.0);
      float inner = all(greaterThan(hi, lo)) ? cover(edge(p - m, (hi - lo) / 2, r)) : 0;
      vec4 far = vec4(p.y + h.y, h.x - p.x, h.y - p.y, p.x + h.x) / max(w, 1e-4); far = mix(far, vec4(1e9), lessThanEqual(w, vec4(0)));
      int side = 0; for (int k = 1; k < 4; k++) if (far[k] < far[side]) side = k;
      fill = above(ready(S.sides[side]) * (1 - inner), fill); }
    c = fill * whole; }
  color = c * shown; }
