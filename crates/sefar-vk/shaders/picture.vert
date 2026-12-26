// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

#version 450
// A picture where it is told to be. For the tests.
layout(location = 0) in vec2 place;
layout(location = 1) in vec2 of_picture;
layout(location = 0) out vec2 at;
void main() {
    at = of_picture;
    gl_Position = vec4(place, 0.0, 1.0);
}
