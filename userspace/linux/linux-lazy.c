// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// Memory given on first touch (docs/memory-performance-plan.md, stage C):
// the cases the plan names. Prints "linux-lazy: all ok".
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#ifndef MAP_FIXED_NOREPLACE
#define MAP_FIXED_NOREPLACE 0x100000
#endif

static int fails;
#define CHECK(c, what) do { if (!(c)) { printf("FAIL: %s\n", what); fails++; } } while (0)

static sigjmp_buf jb;
static void on_segv(int s) { (void)s; siglongjmp(jb, 1); }

static char *shared_page;
static void *toucher(void *a) {
    for (int i = 0; i < 1000; i++) shared_page[(long)a * 8] = 1;
    return 0;
}

int main(void) {
    long G; const long P = 4096;

    // 1. More than the free memory of a small machine (128 MiB, with 66 free of 155 on the 256 MiB test machine),
    // a few pages touched. (Linux, like us, refuses only more than all of
    // RAM: 16 GiB must fail on these test machines.)
    G = 128L << 20;
    char *big = mmap(0, G, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    CHECK(big != MAP_FAILED, "128 MiB mapping is accepted");
    void *huge = mmap(0, 16L << 30, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    CHECK(huge == MAP_FAILED, "16 GiB (more than RAM) is refused");
    if (big != MAP_FAILED) {
        int zero = 1;
        for (long o = 0; o < G; o += G / 16) {
            zero &= big[o] == 0;
            big[o + 1] = 7;
        }
        CHECK(zero, "untouched pages read as zero");
        CHECK(big[G / 2 + 1] == 7, "touched pages keep what was written");
    }

    // 2. read() into a page never touched.
    int pf[2];
    pipe(pf);
    write(pf[1], "hello", 5);
    char *r = mmap(0, P, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    CHECK(read(pf[0], r, 5) == 5 && memcmp(r, "hello", 5) == 0, "read() fills an untouched page");

    // 3. fork: the child gets the promise and its own copy.
    char *f = mmap(0, 4 * P, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    f[0] = 'p';
    pid_t c = fork();
    if (c == 0) {
        int ok = f[0] == 'p' && f[P] == 0;
        f[P] = 'c';
        f[2 * P] = 'c';
        _exit(ok ? 0 : 1);
    }
    int st = -1;
    waitpid(c, &st, 0);
    CHECK(WIFEXITED(st) && WEXITSTATUS(st) == 0, "fork child sees parent data and zeros");
    CHECK(f[P] == 0 && f[2 * P] == 0, "child writes stay in the child");

    // 4. PROT_NONE is a guard: SIGSEGV, also after mprotect(PROT_NONE).
    signal(SIGSEGV, on_segv);
    char *g = mmap(0, 2 * P, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    int faulted = 0;
    if (sigsetjmp(jb, 1) == 0) g[0] = 1; else faulted = 1;
    CHECK(faulted, "PROT_NONE page faults");
    CHECK(mprotect(g, P, PROT_READ | PROT_WRITE) == 0, "mprotect of a reserved range");
    g[0] = 3;
    CHECK(g[0] == 3, "page usable after mprotect");
    char *h = mmap(0, P, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    mprotect(h, P, PROT_NONE); // never touched before
    faulted = 0;
    if (sigsetjmp(jb, 1) == 0) h[0] = 1; else faulted = 1;
    CHECK(faulted, "untouched page made PROT_NONE faults");
    signal(SIGSEGV, SIG_DFL);

    // 5. munmap of part, then MAP_FIXED_NOREPLACE.
    char *m = mmap(0, 4 * P, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    m[0] = 1;
    CHECK(munmap(m + P, P) == 0, "partial munmap");
    void *again = mmap(m + 2 * P, P, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
    CHECK(again == MAP_FAILED && errno == EEXIST, "NOREPLACE sees an untouched page as taken");
    again = mmap(m + P, P, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
    CHECK(again == m + P, "NOREPLACE maps the hole munmap left");

    // 6. mremap grows and keeps data, touched or not.
    char *a = mmap(0, 2 * P, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    a[0] = 9;
    char *b = mremap(a, 2 * P, 64 * P, MREMAP_MAYMOVE);
    CHECK(b != MAP_FAILED && b[0] == 9 && b[P] == 0 && b[63 * P] == 0, "mremap keeps data, zeros the rest");

    // 7. Two threads touch the same new page at once.
    shared_page = mmap(0, P, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    pthread_t t[4];
    for (long i = 0; i < 4; i++) pthread_create(&t[i], 0, toucher, (void *)i);
    for (int i = 0; i < 4; i++) pthread_join(t[i], 0);
    CHECK(shared_page[0] == 1 && shared_page[24] == 1, "threads share one page");

    // 8. brk grows lazily too.
    char *top = (char *)syscall(SYS_brk, 0);
    CHECK((char *)syscall(SYS_brk, top + (64 << 20)) == top + (64 << 20), "brk by 64 MiB");
    top[(64 << 20) - 1] = 5;
    CHECK(top[(64 << 20) - 1] == 5 && top[0] == 0, "brk pages read zero until written");

    if (fails) { printf("linux-lazy: failed\n"); return 1; }
    printf("linux-lazy: all ok\n");
    return 0;
}
