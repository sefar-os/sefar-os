// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// The demo cube with a picture on each side, upright and not mirrored.
layout(set = 0, binding = 0) uniform Scene {
    mat4 view;
    mat4 turn;
    vec4 light;
};
layout(location = 0) in vec3 place;
layout(location = 1) in vec3 facing;
layout(location = 2) in vec3 color;
layout(location = 0) out vec3 out_color;
layout(location = 1) out vec2 on_face;
layout(location = 2) out float bright;

void main() {
    vec3 n = normalize((turn * vec4(facing, 0.0)).xyz);
    bright = 0.25 + 0.75 * max(dot(n, light.xyz), 0.0);
    out_color = color * bright;
    vec3 side = abs(facing);
    on_face = side.x > 0.5 ? vec2(-facing.x * place.z, place.y)
            : side.y > 0.5 ? vec2(place.x, -facing.y * place.z)
                           : vec2(facing.z * place.x, place.y);
    gl_Position = view * turn * vec4(place, 1.0);
}
