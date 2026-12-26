// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
layout(push_constant) uniform P { int stop; };
layout(location = 0) out vec4 pixel;
void main() {
    int n = 1;
    while (n != stop) n = n * 3 + 1;
    pixel = vec4(float(n));
}
