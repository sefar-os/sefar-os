// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Neighbours' numbers in a program of several ways: all of a square go
// through the loop together, then some are left out.
layout(location = 0) in vec4 place;
layout(location = 0) out vec4 color;
void main() {
    float sum = 0.0;
    for (int n = 1; n < 5; n++) {
        float v = place.x * float(n) * 0.35 - place.y * 0.9;
        sum += (v - v * v * v * 0.4) / float(n);
    }
    vec2 slope = vec2(dFdx(sum), dFdy(sum));
    if (sum * 0.5 + place.w > 1.37) discard;
    color = vec4(0.5 + slope * 60.0, 0.5 + sum * 0.24, 1.0);
}
