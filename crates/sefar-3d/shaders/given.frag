// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Numbers that are the same for the whole picture: at places the program
// knows, at places it works out, past the end of what it was given (only
// `count` of the list are there), and from a second block.
layout(set = 0, binding = 1) uniform A {
    vec4 tint;
    mat4 turn;
    int count;
    vec4 list[12];
};
layout(set = 0, binding = 5) uniform B { vec3 other; float last; };
layout(location = 0) in vec4 at;
layout(location = 0) out vec4 pixel;

void main() {
    vec4 sum = vec4(0.0);
    for (int i = 0; i < count; i++) sum += list[i] * at.x;
    int n = int(at.y * 15.0);
    vec4 one = turn * vec4(at.xy, 0.5, 1.0) + tint * last;
    pixel = 0.06 * sum + 0.3 * list[n] + 0.25 * one * other.xyzx;
}
