// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Rings with edges as wide as a pixel wherever they are, and how steep the
// numbers are.
layout(location = 0) in vec4 place;
layout(location = 0) out vec4 color;
void main() {
    vec2 at = place.xy * 6.0 - 3.0;
    float far = dot(at, at);
    float wide = fwidth(far);
    float ring = abs(fract(far * 0.31) - 0.5) * 2.0;
    float edge = clamp((ring - 0.5) / (wide * 0.62 + 0.001) + 0.5, 0.0, 1.0);
    color = vec4(edge, 0.5 + dFdx(far) * 2.0, 0.5 + dFdy(far) * 2.0, 1.0 - wide);
}
