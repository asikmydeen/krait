/* What several shaders of the window need: the same as in `kw_shader` of the Mac, line by line. */
#define saturate(x) clamp(x, 0.0, 1.0)
struct Shape { vec4 box, radius, color, clip, clip_radius, widths, more, uv, from; vec4 sides[4]; };
struct Stop { vec4 color, place; };
struct Filter { vec4 what, color; };

float edge(vec2 p, vec2 half_size, vec4 r) {
  float k = p.x < 0 ? (p.y < 0 ? r.x : r.w) : (p.y < 0 ? r.y : r.z);
  vec2 d = abs(p) - half_size + k; return min(max(d.x, d.y), 0.0) + length(max(d, 0.0)) - k; }
float cover(float d) { return saturate(0.5 - d); }
vec4 above(vec4 a, vec4 b) { return a + b * (1 - a.a); }
vec4 ready(vec4 c) { return vec4(c.rgb * c.a, c.a); }
