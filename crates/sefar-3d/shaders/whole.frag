// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Whole numbers, with a sign and without.
layout(location = 0) in vec4 at;
layout(location = 0) out vec4 pixel;

void main() {
    ivec2 cell = ivec2(floor(at.xy * 20.0)) - 9;
    uint h = uint(cell.x * 7919 + cell.y) * 2654435761u;
    h = (h ^ h >> 15) * 2246822519u;
    int whole = cell.x / 3 + cell.y % 4 + (cell.x * 513 >> 5) + min(cell.x, cell.y) - abs(cell.y) + sign(cell.x);
    uint rest = h % 97u + (h / 16777216u << 2) + (uint(whole) & 63u | 5u);
    pixel = vec4(float(whole & 127) / 127.0, float(h >> 24) / 255.0, float(rest % 256u) / 255.0,
        float(uint(at.y * 200.0) / 7u) / 30.0);
}
