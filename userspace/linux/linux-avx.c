// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// AVX state of Linux programs (docs/memory-performance-plan.md, stage B1).
// Checks: the OS has turned AVX on (CPUID OSXSAVE, XCR0 has SSE and AVX);
// a thread's YMM registers survive being switched out while other threads
// use other values; a signal handler that changes them does not change the
// interrupted code's (the signal frame keeps the full state, as Linux).
// Prints "linux-avx: all ok", or "linux-avx: no avx" where the CPU lacks it.
#include <cpuid.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sched.h>

static int fails;
#define CHECK(c, what) do { if (!(c)) { printf("FAIL: %s\n", what); fails++; } } while (0)

static void set_ymm0(uint32_t v) {
    uint32_t a[8];
    for (int i = 0; i < 8; i++) a[i] = v + i;
    __asm__ volatile("vmovdqu %0, %%ymm0" :: "m"(a) : "xmm0");
}

static int ymm0_is(uint32_t v) {
    uint32_t a[8];
    __asm__ volatile("vmovdqu %%ymm0, %0" : "=m"(a));
    for (int i = 0; i < 8; i++)
        if (a[i] != v + i) return 0;
    return 1;
}

// Load ymm0, give the CPU away (sched_yield) and spin, then read ymm0
// back: all in one asm block, so the compiler cannot use xmm0 meanwhile.
static int survives_switches(uint32_t v) {
    uint32_t in[8], out[8];
    for (int i = 0; i < 8; i++) in[i] = v + i;
    __asm__ volatile(
        "vmovdqu %1, %%ymm0\n"
        "mov $64, %%r8d\n"
        "1: mov $24, %%eax\n"      /* sched_yield */
        "syscall\n"
        "mov $20000, %%r9d\n"
        "2: dec %%r9d\n"            /* spin: timer interrupts land here */
        "jnz 2b\n"
        "dec %%r8d\n"
        "jnz 1b\n"
        "vmovdqu %%ymm0, %0\n"
        : "=m"(out) : "m"(in) : "rax", "rcx", "r11", "r8", "r9", "xmm0", "memory");
    return memcmp(in, out, sizeof in) == 0;
}

static void *worker(void *arg) {
    long bad = 0;
    for (int i = 0; i < 20; i++)
        bad += !survives_switches((uint32_t)(uintptr_t)arg + i);
    return (void *)bad;
}

static void handler(int s) {
    (void)s;
    set_ymm0(0xdead0000); // must not leak into the interrupted code
}

int main(void) {
    unsigned a, b, c, d;
    __cpuid(1, a, b, c, d);
    if (!(c & (1u << 28))) { printf("linux-avx: no avx\n"); return 0; }
    CHECK(c & (1u << 27), "CPUID OSXSAVE is set");
    if (!(c & (1u << 27))) { printf("linux-avx: failed\n"); return 1; }
    uint32_t lo, hi;
    __asm__ volatile("xgetbv" : "=a"(lo), "=d"(hi) : "c"(0));
    CHECK((lo & 6) == 6, "XCR0 enables SSE and AVX");

    pthread_t t[4];
    for (int i = 0; i < 4; i++)
        pthread_create(&t[i], 0, worker, (void *)(uintptr_t)(0x1000 * (i + 1)));
    long bad = (long)worker((void *)(uintptr_t)0x9000);
    for (int i = 0; i < 4; i++) { void *r; pthread_join(t[i], &r); bad += (long)r; }
    CHECK(bad == 0, "YMM registers survive thread switches");

    signal(SIGUSR1, handler);
    set_ymm0(0x5a5a0000);
    raise(SIGUSR1);
    CHECK(ymm0_is(0x5a5a0000), "YMM registers survive a signal handler");

    if (fails) { printf("linux-avx: failed\n"); return 1; }
    printf("linux-avx: all ok\n");
    return 0;
}
