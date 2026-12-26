// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Textures as programs use them: through a function, two at once, and one
// looked up where the other says.
layout(set = 0, binding = 3) uniform sampler2D first;
layout(set = 1, binding = 0) uniform sampler2D second;
layout(location = 0) in vec4 place;
layout(location = 0) out vec4 pixel;

vec4 twice(sampler2D from, vec2 at) {
    return 0.5 * (texture(from, at) + textureLod(from, at.yx, 0.0));
}

void main() {
    vec4 a = twice(first, place.xy);
    vec4 b = texture(second, place.zw + a.rg * 0.25);
    pixel = vec4(a.rgb * b.a, b.r);
}
