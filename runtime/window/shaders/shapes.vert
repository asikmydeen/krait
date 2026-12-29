#version 450
#extension GL_GOOGLE_include_directive : enable
#include "common.glsl"
layout(set = 0, binding = 0, std430) readonly buffer Shapes { Shape shapes[]; };
layout(push_constant) uniform View { vec4 view; };
layout(location = 0) out vec2 out_p;
layout(location = 1) out vec2 out_uv;
layout(location = 2) flat out uint out_i;
#define S shapes[gl_InstanceIndex]

void main() {
  vec2 c = vec2(gl_VertexIndex & 1, gl_VertexIndex >> 1); float more = S.more.y; vec4 box = S.box, clip = S.clip, uv = S.uv;
  vec2 lo = box.xy - more, hi = box.xy + box.zw + more;
  lo = max(lo, clip.xy); hi = max(min(hi, clip.zw), lo);
  vec2 p = mix(lo, hi, c); out_p = p; out_i = gl_InstanceIndex;
  out_uv = mix(uv.xy, uv.zw, (p - box.xy) / max(box.zw, 1e-4));
  /* Here -1 is the top, and on the Mac it is the bottom. */
  gl_Position = vec4((p - view.xy) / view.zw * 2 - 1, 0, 1); }
