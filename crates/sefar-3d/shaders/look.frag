// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// A texture as it is.
layout(set = 0, binding = 0) uniform sampler2D picture;
layout(location = 0) in vec4 at;
layout(location = 0) out vec4 pixel;
void main() { pixel = texture(picture, at.xy); }
