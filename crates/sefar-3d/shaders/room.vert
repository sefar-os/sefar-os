// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// The room of the demo: things in a world, seen by an eye.
layout(set = 0, binding = 0) uniform Room {
    mat4 view;
    mat4 turn;
    vec4 eye;
};
layout(location = 0) in vec3 place;
layout(location = 1) in vec3 facing;
layout(location = 2) in vec4 color;
layout(location = 0) out vec3 way;
layout(location = 1) out vec3 out_facing;
layout(location = 2) out vec4 out_color;

void main() {
    vec4 world = turn * vec4(place, 1.0);
    way = world.xyz - eye.xyz;
    out_facing = (turn * vec4(facing, 0.0)).xyz;
    out_color = color;
    gl_Position = view * world;
}
