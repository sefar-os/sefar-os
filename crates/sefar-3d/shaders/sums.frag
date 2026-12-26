// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// The functions of the language, of numbers with a fraction.
layout(location = 0) in vec4 at;
layout(location = 0) out vec4 pixel;

void main() {
    vec2 p = at.xy * 6.0 - 3.0;
    float waves = sin(p.x * 2.0) * cos(p.y) + 0.25 * tan(p.x * 0.25);
    float powers = exp(-abs(p.x)) + 0.25 * log2(p.y + 4.0) + 0.1 * pow(at.x + 0.5, 2.5);
    float angles = atan(at.y + 0.1, at.x - 0.5) / 3.2 + 0.1 * asin(at.x * 0.9);
    vec2 steps = round(p * 1.7) * 0.1 + trunc(p * 1.3) * 0.1 + sign(p) * 0.05;
    if (isnan(at.x) || isinf(p.y)) angles = 3.0;
    pixel = vec4(waves * 0.4 + 0.5, powers * 0.5, 0.5 * angles + 0.25 * (steps.x + steps.y) + 0.25,
        0.5 * angles + 0.4 + mod(p.x, 1.5) * 0.1);
}
