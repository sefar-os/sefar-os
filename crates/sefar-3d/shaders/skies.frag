// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// A cube at a given level, and more than its own.
layout(location = 0) in vec4 place;
layout(location = 0) out vec4 color;
layout(binding = 0) uniform samplerCube sky;
void main() {
    color = 0.5 * (textureLod(sky, place.xyz, place.w * 4.0) + texture(sky, place.zxy, 0.7));
}
