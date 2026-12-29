// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// A file as large as a language model (3 GiB) on /data: written whole, read
// back whole (docs/sefar-ai-model-plan.md). Skipped without a /data.
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define PART (4u << 20)
#define PARTS 768u // 3 GiB
static const char *NAME = "/data/big.bin";
static int failed;
static void check(int ok, const char *what) {
    printf("[c-bigfile] %s: %s\n", ok ? "ok" : "FAILED", what);
    fflush(stdout);
    failed += !ok;
}

int main(void) {
    int fd = open(NAME, O_CREAT | O_RDWR | O_TRUNC, 0600);
    if (fd < 0) { printf("[c-bigfile] skipped: no /data\n[c-bigfile] 0 failed\n"); return 0; }
    uint64_t *b = malloc(PART);
    int ok = 1;
    for (uint32_t i = 0; ok && i < PARTS; i++) {
        for (uint32_t k = 0; k < PART / 8; k += 64) b[k] = ((uint64_t)i << 32) | k;
        for (size_t at = 0; ok && at < PART;) {
            ssize_t n = write(fd, (char *)b + at, PART - at);
            if (n <= 0) { printf("[c-bigfile] write: %s\n", strerror(errno)); ok = 0; } else at += n;
        }
        if (i % 128 == 127) { printf("[c-bigfile] %u MiB written\n", (i + 1) * 4); fflush(stdout); }
    }
    check(ok, "3 GiB written");
    struct stat st;
    check(fstat(fd, &st) == 0 && st.st_size == (off_t)PART * PARTS, "its size is 3 GiB");
    check(lseek(fd, 0, SEEK_SET) == 0, "back to the start");
    uint32_t wrong = 0;
    for (uint32_t i = 0; ok && i < PARTS; i++) {
        size_t at = 0;
        memset(b, 0xff, PART);
        while (at < PART) {
            ssize_t n = read(fd, (char *)b + at, PART - at);
            if (n <= 0) break;
            at += n;
        }
        for (uint32_t k = 0; k < PART / 8; k += 64) wrong += b[k] != (((uint64_t)i << 32) | k);
    }
    check(ok && wrong == 0, "every part read back right");
    free(b);

    close(fd);
    unlink(NAME);
    printf("[c-bigfile] %d failed\n", failed);
    return failed;
}
