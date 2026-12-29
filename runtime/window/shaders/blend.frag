#version 450
#extension GL_GOOGLE_include_directive : enable
#include "common.glsl"
#include "put.glsl"
#include "put_frag.glsl"
layout(set = 2, binding = 0) uniform texture2D copy;
layout(location = 0) out vec4 color;

/* What `mix-blend-mode` makes of a layer and what is behind it, by the numbers of `blend_name`. */
vec3 with_light(vec3 c, float l) {
  c += l - dot(c, vec3(0.3, 0.59, 0.11)); float least = min(c.r, min(c.g, c.b)), most = max(c.r, max(c.g, c.b));
  if (least < 0) c = l + (c - l) * l / max(l - least, 1e-6);
  if (most > 1) c = l + (c - l) * (1 - l) / max(most - l, 1e-6);
  return c; }
vec3 as_colorful(vec3 c, vec3 from) {
  float least = min(c.r, min(c.g, c.b)), most = max(c.r, max(c.g, c.b)), s = max(from.r, max(from.g, from.b)) - min(from.r, min(from.g, from.b));
  return most > least ? (c - least) * s / (most - least) : vec3(0); }
float blended_one(int mode, float b, float s) {
  switch (mode) {
  case 6: return b <= 0 ? 0.0 : s >= 1 ? 1.0 : min(1.0, b / (1 - s));
  case 7: return b >= 1 ? 1.0 : s <= 0 ? 0.0 : 1 - min(1.0, (1 - b) / s);
  case 8: return s <= 0.5 ? 2 * b * s : 1 - 2 * (1 - b) * (1 - s);
  case 9: return s <= 0.5 ? b - (1 - 2 * s) * b * (1 - b) : b + (2 * s - 1) * ((b <= 0.25 ? ((16 * b - 12) * b + 4) * b : sqrt(b)) - b);
  } return s; }
vec4 blended(int mode, vec4 over, vec4 behind) {
  if (mode == 16) return min(over + behind, vec4(1));
  vec3 s = over.a > 0 ? min(over.rgb / over.a, vec3(1)) : vec3(0), b = behind.a > 0 ? min(behind.rgb / behind.a, vec3(1)) : vec3(0), c = s; const vec3 grays = vec3(0.3, 0.59, 0.11);
  switch (mode) {
  case 1: c = b * s; break;
  case 2: c = b + s - b * s; break;
  case 3: c = vec3(blended_one(8, s.r, b.r), blended_one(8, s.g, b.g), blended_one(8, s.b, b.b)); break;
  case 4: c = min(b, s); break;
  case 5: c = max(b, s); break;
  case 6: case 7: case 8: case 9: c = vec3(blended_one(mode, b.r, s.r), blended_one(mode, b.g, s.g), blended_one(mode, b.b, s.b)); break;
  case 10: c = abs(b - s); break;
  case 11: c = b + s - 2 * b * s; break;
  case 12: c = with_light(as_colorful(s, b), dot(b, grays)); break;
  case 13: c = with_light(as_colorful(b, s), dot(b, grays)); break;
  case 14: c = with_light(s, dot(b, grays)); break;
  case 15: c = with_light(b, dot(s, grays)); break;
  }
  return vec4(over.rgb * (1 - behind.a) + behind.rgb * (1 - over.a) + over.a * behind.a * c, over.a + behind.a * (1 - over.a)); }

/* A layer that is mixed with a copy of what is there. */
void main() {
  vec4 behind = textureLod(sampler2D(copy, soft), (gl_FragCoord.xy + s.view.xy - s.last.xy) * s.last.zw, 0);
  vec4 c = filtered(look(in_uv), int(s.more.y)) * s.more.x * clipped(gl_FragCoord.xy + s.view.xy);
  color = blended(int(s.more.z), c * left_of(in_q, c.a), behind); }
