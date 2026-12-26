// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Not for drawing: the tests run it and work out the same in Rust.
struct Part { float a; vec2 b; };
layout(set = 1, binding = 2) uniform Numbers {
    float head;
    float list[5];
    layout(row_major) mat3 rows;
    mat2x3 columns;
    Part parts[3];
};
layout(push_constant) uniform Push { int which; };
layout(location = 0) in vec4 x;
layout(location = 1) in vec3 y;
layout(location = 0) out vec4 a;
layout(location = 1) out vec4 b;
layout(location = 2) out vec4 c;
layout(location = 3) out vec4 d;
layout(location = 4) out vec4 e;
layout(location = 5) out vec4 f;
layout(location = 6) out vec4 g;
layout(location = 7) out vec4 h;
layout(location = 8) out vec4 k;
layout(location = 9) out mat2 m;

float twice(float v, out float half_of) {
    if (v > 1.0) { half_of = v * 0.5; return v * 2.0; }
    half_of = -v;
    return v;
}
float pick(int n) {
    switch (n) {
        case 0: return 10.0;
        case 1:
        case 2: return 20.0;
        case 7: n = 3;  // falls through
        default: return float(n);
    }
}
void main() {
    int n = gl_VertexIndex;
    a = vec4(sin(x.x), cos(x.x), exp2(y.x), log2(x.y));
    b = vec4(pow(x.y, y.x), sqrt(x.y), inversesqrt(x.y), atan(y.x, y.y));
    c = vec4(floor(x.x), ceil(x.x), fract(x.x), mod(x.x, 1.75));
    vec3 v = normalize(y + vec3(0.0, 0.0, 3.0));
    d = vec4(cross(v, x.xyz), distance(v, x.xyz));
    e = vec4(reflect(x.xyz, v), smoothstep(-2.0, 2.0, x.x));
    // Numbers written and read by places worked out here.
    float own[6];
    for (int i = 0; i < 6; i++) own[i] = float(i * i) + x.x;
    own[n % 6] = -1.0;
    float sum = 0.0;
    for (int i = 0; i < 6; i++) { if (i == 4) continue; sum += own[i]; }
    f = vec4(sum, own[(n + 1) % 6], list[n % 5], parts[n % 3].b.y);
    float half_of;
    float t = twice(x.x, half_of);
    g = vec4(t, half_of, pick(n), pick(which));
    int i = int(x.x * 100.0);
    uint u = uint(n) * 2654435761u;
    h = vec4(float(i / 7), float(i % 7), float(u >> 7), float((i << 3) ^ -5));
    vec3 r = rows * y;
    vec2 q = y * columns;
    k = vec4(r, q.x + q.y + head + rows[1][2] + rows[n % 3].x);
    m = outerProduct(x.xy, y.yz) * mat2(1.0, 2.0, 3.0, 4.0);
    m = transpose(m);
    vec4 z = x;
    z.zx = y.xy;
    z[n % 4] += 100.0;
    gl_Position = any(lessThan(x, vec4(0.0))) ? z : z.wzyx;
}
