// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// AVX in native programs: each thread's YMM registers survive being switched
// out while other threads use other values (docs/sefar-ai-model-plan.md).
#include <cpuid.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

// All in one asm block, so the compiler cannot use xmm0 meanwhile. The timer
// switches threads during the spin: there are more threads than processors.
static int survives(uint32_t v) {
    uint32_t in[8], out[8];
    for (int i = 0; i < 8; i++) in[i] = v + i;
    __asm__ volatile("vmovdqu %1, %%ymm0\n"
                     "mov $3000000, %%r9d\n"
                     "1: dec %%r9d\n"
                     "jnz 1b\n"
                     "vmovdqu %%ymm0, %0\n"
                     : "=m"(out) : "m"(in) : "r9", "xmm0", "cc", "memory");
    return memcmp(in, out, sizeof in) == 0;
}

static void *worker(void *arg) {
    long bad = 0;
    for (int i = 0; i < 40; i++) bad += !survives((uint32_t)(uintptr_t)arg + i);
    return (void *)bad;
}

int main(void) {
    int failed = 0;
    unsigned a, b, c, d;
    __cpuid(1, a, b, c, d);
    if (!(c & (1u << 28))) { printf("[c-avx] skipped: no AVX\n[c-avx] 0 failed\n"); return 0; }
    uint32_t lo = 0, hi;
    if (c & (1u << 27)) __asm__ volatile("xgetbv" : "=a"(lo), "=d"(hi) : "c"(0));
    int on = (lo & 6) == 6;
    printf("[c-avx] %s: the system turned AVX on\n", on ? "ok" : "FAILED");
    if (!on) { printf("[c-avx] 1 failed\n"); return 1; }
    pthread_t t[5];
    long bad = 0;
    for (int i = 0; i < 5; i++) pthread_create(&t[i], 0, worker, (void *)(uintptr_t)(0x1000 * (i + 1)));
    for (int i = 0; i < 5; i++) { void *r; pthread_join(t[i], &r); bad += (long)r; }
    printf("[c-avx] %s: YMM registers kept across thread switches (%ld lost)\n", bad ? "FAILED" : "ok", bad);
    failed += bad != 0;
    printf("[c-avx] %d failed\n", failed);
    return failed;
}
