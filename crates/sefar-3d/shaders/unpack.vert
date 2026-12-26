// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Small numbers kept together in one, as ANGLE gives its own.
layout(location = 0) in uint four;
layout(location = 0) out vec4 signed_bytes;
layout(location = 1) out vec4 bytes;
layout(location = 2) out vec4 halves;
void main() {
    signed_bytes = unpackSnorm4x8(four);
    bytes = unpackUnorm4x8(four);
    halves = vec4(unpackSnorm2x16(four), unpackUnorm2x16(four));
    gl_Position = vec4(0.0);
}
