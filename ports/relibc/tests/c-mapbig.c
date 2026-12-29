// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Parts of a file mapped, larger and larger, up to more than the memory:
// every one must work or be refused, and the system must go on
// (docs/sefar-ai-model-plan.md). Skipped without /data/map.bin (1 GiB); what
// the pages hold is checked with /data/pages.bin.
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

// Every page of /data/pages.bin starts with its own number: mapped from the
// start and from its fourth page, each must show the right one, the last page
// (1234 bytes) too, with zeros after the end.
static int right_bytes(void) {
    enum { WHOLE = 3 * 8192, TAIL = 1234 };
    int fd = open("/data/pages.bin", O_RDONLY), bad = 0;
    if (fd < 0) return 0;
    for (int from = 0; from <= 3; from += 3) {
        size_t pages = WHOLE + 1 - from;
        unsigned char *m = mmap(0, pages * 4096, PROT_READ, MAP_PRIVATE, fd, from * 4096L);
        if (m == MAP_FAILED) { perror("[c-mapbig] pages.bin"); return 1; }
        for (size_t i = 0; i < pages; i++) {
            unsigned got, end;
            memcpy(&got, m + i * 4096, 4);
            memcpy(&end, m + i * 4096 + TAIL - 4, 4);
            bad += got != i + from + 1 || end != i + from + 1;
        }
        for (int k = TAIL; k < 4096; k++) bad += m[(pages - 1) * 4096 + k] != 0;
        munmap(m, pages * 4096);
    }
    close(fd);
    printf("[c-mapbig] %s: %d pages by number, from page 0 and 3 (%d wrong)\n",
           bad ? "FAILED" : "ok", WHOLE + 1, bad);
    return bad != 0;
}

static volatile int stop;
// Meanwhile, work that needs small pieces of kernel memory.
static void *others(void *arg) {
    (void)arg;
    while (!stop) {
        int p[2];
        if (pipe(p) == 0) { close(p[0]); close(p[1]); }
    }
    return 0;
}
static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}
static void maps(int fd, const char *how) {
    for (size_t mib = 64; mib <= 640; mib += 64) {
        double t = now();
        void *m = mmap(0, mib << 20, PROT_READ, MAP_PRIVATE, fd, 0);
        printf("[c-mapbig] %s, %zu MiB: %s, %.1f s\n", how, mib, m == MAP_FAILED ? strerror(errno) : "mapped", now() - t);
        fflush(stdout);
        if (m != MAP_FAILED) munmap(m, mib << 20);
    }
}

int main(void) {
    if (right_bytes()) return 1;
    int fd = open("/data/map.bin", O_RDONLY);
    if (fd < 0) { printf("[c-mapbig] skipped: no /data/map.bin\n[c-mapbig] 0 failed\n"); return 0; }
    maps(fd, "alone");
    pthread_t t;
    pthread_create(&t, 0, others, 0);
    maps(fd, "with other work");
    stop = 1;
    pthread_join(t, 0);
    printf("[c-mapbig] ok: the system went on after every mapping\n[c-mapbig] 0 failed\n");
    return 0;
}
