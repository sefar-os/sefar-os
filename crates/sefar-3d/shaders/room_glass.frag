// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// See-through, less so at the edges.
layout(location = 0) in vec3 way;
layout(location = 1) in vec3 facing;
layout(location = 2) in vec4 color;
layout(location = 0) out vec4 pixel;
void main() {
    vec2 edge = smoothstep(vec2(0.90), vec2(0.97), abs(color.zw));
    float rim = max(edge.x, edge.y);
    vec3 tint = vec3(color.x, color.y, 1.0 - color.x);
    pixel = vec4(mix(tint, vec3(1.0), rim * 0.7), 0.34 + 0.5 * rim);
}
