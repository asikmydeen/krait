layout(set = 0, binding = 4) uniform sampler soft;
layout(set = 1, binding = 0) uniform texture2D from;
layout(location = 0) in vec2 in_q;
layout(location = 1) in vec2 in_uv;

/* Only the first level: a layer has no other. */
vec4 look(vec2 uv) { return textureLod(sampler2D(from, soft), uv, 0); }

vec4 filtered(vec4 c, int n) {
  if (n == 0) return c;
  vec3 x = c.a > 0 ? c.rgb / c.a : vec3(0); float a = c.a;
  for (int k = 0; k < n; k++) {
    float v = s.filters[k].what.y; float gray = dot(x, vec3(0.2126, 0.7152, 0.0722));
    switch (int(s.filters[k].what.x)) {
    case 2: x *= v; break;
    case 3: x = (x - 0.5) * v + 0.5; break;
    case 4: x = mix(x, vec3(gray), saturate(v)); break;
    case 5: { float s = sin(v * 3.14159265 / 180), o = cos(v * 3.14159265 / 180);
      x = vec3(dot(x, vec3(0.213 + o * 0.787 - s * 0.213, 0.715 - o * 0.715 - s * 0.715, 0.072 - o * 0.072 + s * 0.928)),
        dot(x, vec3(0.213 - o * 0.213 + s * 0.143, 0.715 + o * 0.285 + s * 0.140, 0.072 - o * 0.072 - s * 0.283)),
        dot(x, vec3(0.213 - o * 0.213 - s * 0.787, 0.715 - o * 0.715 + s * 0.715, 0.072 + o * 0.928 + s * 0.072))); break; }
    case 6: x = mix(x, 1 - x, saturate(v)); break;
    case 7: x = mix(vec3(dot(x, vec3(0.213, 0.715, 0.072))), x, v); break;
    case 8: { float t = 1 - saturate(v);
      x = vec3(dot(x, vec3(0.393 + 0.607 * t, 0.769 - 0.769 * t, 0.189 - 0.189 * t)), dot(x, vec3(0.349 - 0.349 * t, 0.686 + 0.314 * t, 0.168 - 0.168 * t)), dot(x, vec3(0.272 - 0.272 * t, 0.534 - 0.534 * t, 0.131 + 0.869 * t))); break; }
    case 9: a *= saturate(v); break;
    }
    x = saturate(x); }
  return vec4(x * a, a); }

/* How much is left of a plane in 3D that others cut. The part that is behind is drawn first, and has just as much at the line that both
   together are what the plane is without a cut, where `a` is how much of it covers what is behind it. */
float left_of(vec2 q, float a) {
  float all = 1;
  for (int k = 0; k < 8 && s.cuts[k].w != 0; k++) {
    float d = dot(s.cuts[k].xy, q) + s.cuts[k].z, c = saturate(d / max(length(vec2(dFdx(d), dFdy(d))), 1e-9) + 0.5);
    all *= s.cuts[k].w > 0 ? c : (1 - c) / max(1 - c * a, 1e-4); }
  return all; }

float clipped(vec2 p) {
  vec2 mid = (s.clip.xy + s.clip.zw) / 2, h = (s.clip.zw - s.clip.xy) / 2;
  if (any(greaterThan(s.clip_radius, vec4(0)))) return cover(edge(p - mid, h, s.clip_radius));
  return all(lessThanEqual(abs(p - mid), h)) ? 1 : 0; }
