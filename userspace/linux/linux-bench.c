// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// Timings for docs/memory-performance-plan.md: the same work before and
// after each change. Prints "bench: <what> <microseconds>" lines and
// "linux-bench: done". Not a pass/fail test.
#define _GNU_SOURCE
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

static long long now_us(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000LL + t.tv_nsec / 1000;
}

static int pfd[2], qfd[2];
static void *echo(void *a) {
    (void)a;
    char c;
    while (read(pfd[0], &c, 1) == 1 && c) write(qfd[1], &c, 1);
    return 0;
}
static void *nothing(void *a) { return a; }

int main(void) {
    long long t;

    // 1. 100 sleeps of 1 ms (Linux: about 0.1 s).
    t = now_us();
    for (int i = 0; i < 100; i++) {
        struct timespec d = {0, 1000000};
        nanosleep(&d, 0);
    }
    printf("bench: sleep-1ms-x100 %lld\n", now_us() - t);

    // 2. 2000 round trips between two threads over pipes.
    pipe(pfd); pipe(qfd);
    pthread_t e;
    pthread_create(&e, 0, echo, 0);
    t = now_us();
    for (int i = 0; i < 2000; i++) {
        char c = 'x';
        write(pfd[1], &c, 1);
        read(qfd[0], &c, 1);
    }
    printf("bench: pipe-pingpong-x2000 %lld\n", now_us() - t);
    char z = 0; write(pfd[1], &z, 1); pthread_join(e, 0);

    // 3. 200 threads created and joined.
    t = now_us();
    for (int i = 0; i < 200; i++) {
        pthread_t th;
        pthread_create(&th, 0, nothing, 0);
        pthread_join(th, 0);
    }
    printf("bench: thread-create-x200 %lld\n", now_us() - t);

    // 4. 64 MiB mapped, one page touched (Linux: near 0, pages on touch).
    t = now_us();
    char *m = mmap(0, 64 << 20, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (m != MAP_FAILED) { m[0] = 1; munmap(m, 64 << 20); }
    printf("bench: mmap-64m-touch-1 %lld%s\n", now_us() - t, m == MAP_FAILED ? " (failed)" : "");

    // 5. A program file mapped 50 times (Linux: shared, read once).
    t = now_us();
    FILE *f = fopen("/bin/linux-bench", "r");
    long size = 0;
    if (f) { fseek(f, 0, SEEK_END); size = ftell(f); }
    for (int i = 0; f && i < 50; i++) {
        void *p = mmap(0, size, PROT_READ, MAP_PRIVATE, fileno(f), 0);
        if (p != MAP_FAILED) munmap(p, size);
    }
    if (f) fclose(f);
    printf("bench: mmap-file-x50 %lld\n", now_us() - t);

    printf("linux-bench: done\n");
    return 0;
}
