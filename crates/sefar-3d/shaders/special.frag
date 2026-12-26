// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Everything a pixel program gets from the pipeline, a loop whose length
// differs from pixel to pixel, and discard.
layout(location = 1) flat in vec4 color;
layout(location = 0) out vec4 pixel;
void main() {
    ivec2 at = ivec2(gl_FragCoord.xy);
    if ((at.x ^ at.y) == 5) discard;
    int n = 0;
    for (int i = at.x; i > 0; i = i / 2) n += i & 1;
    pixel = vec4(gl_FrontFacing ? color.r : 0.0, float(n) / 255.0, gl_FragCoord.z, 1.0);
}
