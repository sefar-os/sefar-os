// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#version 450
// Ways through a program that differ from pixel to pixel: a loop as long
// as its pixel wants, one inside another with `break` and `continue`, a
// list that is written and read by number, and a function with two ends.
layout(location = 0) in vec4 at;
layout(location = 0) out vec4 pixel;

float side(int n) {
    if (n % 3 == 0) return 0.25;
    return n % 3 == 1 ? 0.5 : 1.0;
}

void main() {
    int x = int(at.x * 24.0), y = int(at.y * 24.0);
    int n = x * 25 + y + 1, steps = 0;
    while (n != 1 && steps < 50) {
        n = (n & 1) == 0 ? n / 2 : 3 * n + 1;
        steps++;
    }
    int sum = 0;
    for (int i = 0; i < x; i++) {
        if ((i + y) % 4 == 0) continue;
        for (int k = i; k < 9; k++) {
            if (k * i > y) break;
            sum += k;
        }
    }
    int list[6];
    for (int i = 0; i < 6; i++) list[i] = i * i + x;
    list[(x + y) % 6] = y;
    pixel = vec4(float(steps) / 50.0, float(sum % 64) / 63.0, float(list[y % 6]) / 48.0, side(x + y));
}
