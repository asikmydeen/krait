#version 450
#extension GL_GOOGLE_include_directive : enable
#include "common.glsl"
#include "put.glsl"
#include "put_frag.glsl"
layout(location = 0) out vec4 color;

/* A layer: `more` is its opacity and how many filters there are. With CUT it is one that is cut. */
void main() {
  color = filtered(look(in_uv), int(s.more.y)) * s.more.x * clipped(gl_FragCoord.xy + s.view.xy);
#ifdef CUT
  color *= left_of(in_q, color.a);
#endif
}
