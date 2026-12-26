// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
layout(location = 0) in vec3 color;
layout(location = 1) in vec2 on_face;
layout(location = 0) out vec4 pixel;

void main() {
    // A lighter frame around each face.
    vec2 edge = smoothstep(vec2(0.86), vec2(0.90), abs(on_face));
    float frame = max(edge.x, edge.y);
    pixel = vec4(mix(color, vec3(1.0), 0.35 * frame), 1.0);
}
