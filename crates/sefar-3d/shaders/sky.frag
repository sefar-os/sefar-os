// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// A cube all around, looked at in a direction of any length.
layout(location = 0) in vec4 place;
layout(location = 0) out vec4 color;
layout(binding = 0) uniform samplerCube sky;
void main() {
    color = texture(sky, place.xyz);
}
