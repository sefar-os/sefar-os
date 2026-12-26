// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// A side shows the sky, more of it the flatter it is looked at.
layout(location = 0) in vec3 way;
layout(location = 1) in vec3 facing;
layout(location = 2) in vec4 color;
layout(location = 0) out vec4 pixel;
layout(binding = 1) uniform samplerCube sky;
void main() {
    vec3 n = normalize(facing);
    vec3 w = normalize(way);
    float flat_ = 1.0 + dot(n, w);
    vec3 seen = texture(sky, reflect(w, n), 0.6).rgb;
    pixel = vec4(mix(color.rgb * (0.70 + 0.3 * n.y), seen, 0.42 + 0.5 * flat_ * flat_), 1.0);
}
