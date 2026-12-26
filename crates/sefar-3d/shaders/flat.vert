// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
layout(location = 0) in vec4 place;
layout(location = 1) in vec4 color;
layout(location = 0) out vec4 smooth_color;
layout(location = 1) flat out vec4 one_color;
void main() {
    gl_Position = place;
    smooth_color = color;
    one_color = color;
}
