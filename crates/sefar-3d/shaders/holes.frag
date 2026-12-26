// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Pixels that are left out: neither color nor depth may stay.
layout(location = 0) in vec4 at;
layout(location = 0) out vec4 pixel;

void main() {
    ivec2 cell = ivec2(at.xy * 11.0);
    if (at.w > 0.5 && (cell.x + cell.y) % 3 == 0) discard;
    pixel = vec4(at.xyz, 1.0);
}
