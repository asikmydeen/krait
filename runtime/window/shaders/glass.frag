#version 450
#extension GL_GOOGLE_include_directive : enable
#include "common.glsl"
#include "put.glsl"
#include "put_frag.glsl"
/* Glass: what is behind it, bent at the edge as by a thick pane with a round rim, which also catches some light.
   How much of it is there has to be blended apart from its alpha. A GPU that cannot do that gets two shaders, for two
   draws: with COVER the first takes away what was there, and with COLOR the second adds the glass. */
layout(set = 2, binding = 0) uniform texture2D shade;
layout(location = 0, index = 0) out vec4 color;
#if !defined COVER && !defined COLOR
layout(location = 0, index = 1) out vec4 cover_of;
#endif

void main() {
  vec2 mid = (s.box.xy + s.box.zw) / 2, h = (s.box.zw - s.box.xy) / 2, p = in_q - mid; float d = edge(p, h, s.radius), whole = cover(d) * clipped(gl_FragCoord.xy + s.view.xy) * left_of(in_q, 1);
  if (s.last.z > 0) whole *= textureLod(sampler2D(shade, soft), (in_q - s.box.xy) * s.last.zw, 0).a;
#ifdef COVER
  color = vec4(whole);
#else
  vec2 per = s.uv.zw, uv = (gl_FragCoord.xy + s.view.xy - s.uv.xy) * per; vec4 c; float bend = s.more.z;
  if (bend > 0) {
    float wide = min(bend, min(h.x, h.y)); float k = saturate(1 + d / wide);
    vec2 n = vec2(edge(p + vec2(0.5, 0), h, s.radius) - edge(p - vec2(0.5, 0), h, s.radius), edge(p + vec2(0, 0.5), h, s.radius) - edge(p - vec2(0, 0.5), h, s.radius));
    n = length(n) > 1e-4 ? normalize(n) : vec2(0);
    float far = (1 - sqrt(max(1 - k * k, 0.0))) * wide; vec2 by = -n * far * per;
    vec4 g = look(min(uv + by, s.last.xy)); c = vec4(look(min(uv + by * 0.94, s.last.xy)).r, g.g, look(min(uv + by * 1.06, s.last.xy)).b, g.a);
    c = filtered(c, int(s.more.y));
    float rim = saturate(1 + d / (1.5 * s.more.w)); float light = dot(n, normalize(vec2(-0.6, -0.8)));
    float shine = rim * (0.12 + 0.55 * pow(max(light, 0.0), 1.5) + 0.3 * pow(max(-light, 0.0), 2.0)) + 0.05 * k * k;
    c = c * (1 - shine) + vec4(shine);
  } else c = filtered(look(min(uv, s.last.xy)), int(s.more.y));
  color = c * whole;
#ifndef COLOR
  cover_of = vec4(whole);
#endif
#endif
}
