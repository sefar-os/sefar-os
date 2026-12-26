// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// A texture as WebGL's programs look at one: how small it is is nobody's
// business here.
layout(location = 0) in vec4 place;
layout(location = 0) out vec4 color;
layout(binding = 0) uniform sampler2D floor_;
void main() {
    color = texture(floor_, place.xy);
}
