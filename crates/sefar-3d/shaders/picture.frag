// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
layout(set = 0, binding = 1) uniform sampler2D picture;
layout(location = 0) in vec3 color;
layout(location = 1) in vec2 on_face;
layout(location = 2) in float bright;
layout(location = 0) out vec4 pixel;

void main() {
    // The picture, and a frame of the side's own color around it.
    vec2 edge = smoothstep(vec2(0.86), vec2(0.90), abs(on_face));
    float frame = max(edge.x, edge.y);
    vec2 at = vec2(0.5 + on_face.x / 1.76, 0.5 - on_face.y / 1.76);
    vec3 inside = texture(picture, at).rgb * bright;
    pixel = vec4(mix(inside, color, frame), 1.0);
}
