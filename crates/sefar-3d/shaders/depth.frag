// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
layout(location = 0) in vec4 color;
layout(location = 0) out vec4 pixel;
void main() { pixel = color; gl_FragDepth = color.a; }
