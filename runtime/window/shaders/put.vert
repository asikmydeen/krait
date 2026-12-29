#version 450
#extension GL_GOOGLE_include_directive : enable
#include "common.glsl"
#include "put.glsl"
layout(location = 0) out vec2 out_q;
layout(location = 1) out vec2 out_uv;

void main() {
  vec2 c = vec2(gl_VertexIndex & 1, gl_VertexIndex >> 1), q = mix(s.box.xy, s.box.zw, c); vec4 r = s.matrix * vec4(q, 0, 1);
  out_q = q; out_uv = mix(s.uv.xy, s.uv.zw, c); vec2 t = (r.xy - s.view.xy * r.w) / s.view.zw;
  /* Here -1 is the top, and on the Mac it is the bottom. */
  gl_Position = vec4(t * 2 - r.w, 0, r.w); }
