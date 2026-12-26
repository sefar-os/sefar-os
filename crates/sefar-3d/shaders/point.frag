// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Where in its point a pixel is.
layout(location = 0) in vec4 color;
layout(location = 0) out vec4 pixel;
void main() { pixel = vec4(gl_PointCoord, color.b, 1.0); }
