// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// A picture nobody painted: every pixel works its own color out, in a loop
// that ends sooner or later (Julia sets), with round windows cut out.
layout(set = 0, binding = 2) uniform Now { vec2 c; int most; };
layout(location = 0) in vec3 color;
layout(location = 1) in vec2 on_face;
layout(location = 2) in float bright;
layout(location = 0) out vec4 pixel;

void main() {
    vec2 z = on_face;
    vec2 corner = abs(z) - 0.86;
    if (min(corner.x, corner.y) > 0.0) discard;
    if (max(abs(z.x), abs(z.y)) > 0.93) {
        pixel = vec4(color, 1.0);
        return;
    }
    z *= 1.45;
    int n = 0;
    for (; n < most; n++) {
        z = vec2(z.x * z.x - z.y * z.y, 2.0 * z.x * z.y) + c;
        if (dot(z, z) > 16.0) break;
    }
    if (n == most) {
        pixel = vec4(vec3(0.05, 0.07, 0.12) * bright, 1.0);
        return;
    }
    float t = (float(n) + 1.0 - log2(0.5 * log2(dot(z, z)))) * 0.045;
    vec3 warm = 0.5 + 0.5 * cos(6.2832 * (t + vec3(0.02, 0.12, 0.28)));
    pixel = vec4(warm * bright, 1.0);
}
