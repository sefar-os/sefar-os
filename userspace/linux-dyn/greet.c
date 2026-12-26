// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* libgreet.so: a shared library linked into linux-dyn at start-up. */
#include <stdio.h>

int greet_calls;
static __thread int per_thread;

int greet(const char *who, char *out, int n) {
    greet_calls++;
    per_thread++;
    return snprintf(out, n, "hello, %s", who);
}

int greet_thread_count(void) { return per_thread; }

/* For the kernel's crash report: a fault inside this library. */
void greet_crash(void) { *(volatile int *)0 = 1; }
