// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Every other way to say which level: the level itself, more or less than
// it would be, given slopes, and a place with a divisor.
layout(location = 0) in vec4 place;
layout(location = 0) out vec4 color;
layout(binding = 0) uniform sampler2D one;
layout(binding = 1) uniform sampler2D two;
void main() {
    vec4 a = textureLod(one, place.xy, place.z * 5.0 - 0.4);
    vec4 b = texture(two, place.xy, 1.3);
    vec4 c = textureGrad(one, place.yx, vec2(0.021, 0.0), vec2(0.0, 0.013 + place.z * 0.1));
    vec4 d = textureProj(two, vec3(place.xy * (1.0 + place.z), 1.0 + place.z));
    color = 0.25 * (a + b + c + d);
}
