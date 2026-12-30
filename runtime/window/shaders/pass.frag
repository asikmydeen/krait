#version 450
#extension GL_GOOGLE_include_directive : enable
#include "common.glsl"
#include "put.glsl"
#include "put_frag.glsl"
layout(set = 2, binding = 0) uniform texture2D shade;
layout(location = 0) out vec4 color;

/* One picture made from another: `more` is what to do, the direction of a blur in the picture and how wide it is. */
void main() {
  int what = int(s.more.x); vec2 lo = s.clip.xy, hi = s.clip.zw;
  if (what == 0) { color = filtered(look(clamp(in_uv, lo, hi)), int(s.radius.x)); return; }
  if (what == 3) { color = look(clamp(in_uv, lo, hi)) * textureLod(sampler2D(shade, soft), (in_uv - s.uv.xy) / (s.uv.zw - s.uv.xy) * s.radius.zw, 0).a; return; }
  if (what == 1) {
    vec2 by = s.more.yz; float w = s.more.w; vec4 sum = look(clamp(in_uv, lo, hi)); float all = 1; int n = int(ceil(w * 3));
    for (int k = 1; k <= n; k += 2) {
      float a = exp(-0.5 * k * k / (w * w)), b = exp(-0.5 * (k + 1) * (k + 1) / (w * w)), g = a + b, o = k + b / g; all += 2 * g;
      sum += g * (look(clamp(in_uv + by * o, lo, hi)) + look(clamp(in_uv - by * o, lo, hi))); }
    color = sum / all; return; }
  vec2 q = in_uv - s.more.yz; float a = all(greaterThanEqual(q, lo)) && all(lessThanEqual(q, hi)) ? textureLod(sampler2D(shade, soft), s.radius.xy + (q - lo) / max(hi - lo, 1e-6) * s.radius.zw, 0).a : 0; vec4 c = s.filters[0].color;
  color = above(look(in_uv), vec4(c.rgb * c.a, c.a) * a); }
