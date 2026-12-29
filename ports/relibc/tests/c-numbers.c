// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

/* Numbers written and read back: %g counts significant digits, not places
 * (Chromium's drawing library stops when 1/255 comes back changed). */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int fails;

static void is(const char *format, int p, double v, const char *right) {
    char b[400];
    snprintf(b, sizeof b, format, p, v);
    if (strcmp(b, right)) {
        printf("[c-numbers] FAILED: %s of %d is %s, not %s\n", format, p, b, right);
        fails++;
    }
}

int main(void) {
    is("%.*g", 9, 1.0f / 255, "0.00392156886");
    is("%.*g", 6, 0.0001, "0.0001");
    is("%.*g", 6, 0.00001234567, "1.23457e-05");
    is("%.*g", 0, 0.25, "0.2");
    is("%.*g", 6, 999999.5, "1e+06");
    is("%.*g", 6, 123456, "123456");
    is("%#.*g", 6, 0.5, "0.500000");
    is("%.*e", 3, 1e-20, "1.000e-20");
    is("%.*e", 2, 9.999, "1.00e+01");
    is("%.*e", 6, 0, "0.000000e+00");
    is("%.*e", 17, 0.1, "1.00000000000000006e-01");
    struct { const char *text; double right; int read; } all[] = {
        {"1e-300x", 1e-300, 6}, {"1e400", HUGE_VAL, 5}, {"-1e-400", -0.0, 7},
        {"123456789012345678901234567890", 123456789012345678901234567890.0, 30},
        {".5e", 0.5, 2}, {"5.e+1", 50, 5}, {"0x1.8p1", 3, 7}, {"0x1p-3", 0.125, 6},
        {"  -7,5", -7, 4}, {"1e99999999999", HUGE_VAL, 13}, {"abc", 0, 0}, {"-inf", -HUGE_VAL, 4},
    };
    for (unsigned i = 0; i < sizeof all / sizeof *all; i++) {
        char *end;
        double v = strtod(all[i].text, &end);
        if (memcmp(&v, &all[i].right, sizeof v) || end - all[i].text != all[i].read) {
            printf("[c-numbers] FAILED: \"%s\" is read as %.17g, %d signs\n", all[i].text, v,
                   (int)(end - all[i].text));
            fails++;
        }
    }
    unsigned long long r = 0x9E3779B97F4A7C15ull;
    int lost = 0;
    for (int i = 0; i < 20000; i++) {
        r ^= r << 13, r ^= r >> 7, r ^= r << 17;
        unsigned half = (unsigned)r;
        float f;
        double d;
        memcpy(&f, &half, sizeof f);
        memcpy(&d, &r, sizeof d);
        char b[64];
        if (f - f == 0) {
            snprintf(b, sizeof b, "%.9g", f);
            lost += (float)strtod(b, 0) != f;
        }
        if (d - d == 0) {
            snprintf(b, sizeof b, "%.17g", d);
            lost += strtod(b, 0) != d;
        }
    }
    printf("[c-numbers] %s: written and read back, %d of 40000 changed\n", lost ? "FAILED" : "ok",
           lost);
    if (!fails) printf("[c-numbers] ok: digits as asked for\n");
    return fails || lost;
}
