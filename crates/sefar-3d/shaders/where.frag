// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Where a pixel is, how deep, and which side of its triangle it shows.
layout(location = 0) in vec4 at;
layout(location = 0) out vec4 pixel;

void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    float half_way = fract(gl_FragCoord.x) + fract(gl_FragCoord.y);
    pixel = vec4(float(p.x ^ p.y) / 255.0, gl_FragCoord.z, gl_FrontFacing ? 0.9 : 0.2,
        half_way * 0.5 + 0.5 * at.x);
}
