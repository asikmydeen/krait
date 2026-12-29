/* One rectangle: `kw_put` of shared.h. */
layout(set = 0, binding = 2, std140) uniform Put { mat4 matrix; vec4 box, uv, view, clip, clip_radius, more, radius, last; Filter filters[8]; vec4 cuts[8]; } s;
