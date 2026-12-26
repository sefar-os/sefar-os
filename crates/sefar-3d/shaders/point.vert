// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// A point as wide as its color says, in pixels.
layout(location = 0) in vec4 place;
layout(location = 1) in vec4 color;
layout(location = 0) out vec4 smooth_color;
void main() {
    gl_Position = place;
    gl_PointSize = color.a;
    smooth_color = color;
}
