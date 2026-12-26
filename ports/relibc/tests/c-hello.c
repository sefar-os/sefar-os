// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(int argc, char **argv) {
    char *p = malloc(64);
    strcpy(p, "native C on Sefar");
    printf("[c-hello] %s, argc=%d argv0=%s\n", p, argc, argv[0]);
    free(p);
    return 0;
}
