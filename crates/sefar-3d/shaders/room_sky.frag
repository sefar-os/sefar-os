// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
layout(location = 0) in vec3 way;
layout(location = 0) out vec4 pixel;
layout(binding = 1) uniform samplerCube sky;
void main() {
    pixel = vec4(texture(sky, way).rgb, 1.0);
}
