// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Tiles up to where the evening swallows them: without levels they would
// flicker long before that.
layout(location = 0) in vec3 way;
layout(location = 2) in vec4 tile;
layout(location = 0) out vec4 pixel;
layout(binding = 1) uniform sampler2D tiles;
void main() {
    float far = smoothstep(8.0, 46.0, length(way.xz));
    vec3 color = texture(tiles, tile.xy).rgb;
    pixel = vec4(mix(color, vec3(0.93, 0.52, 0.30), far), 1.0);
}
