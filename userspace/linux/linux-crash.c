// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* Crashes on purpose, for the kernel's crash report: which file and which
 * offset in it the fault was at.
 *   linux-crash kill      a write to address 0, no handler: the kernel
 *                         ends the process.
 *   linux-crash handler   the same with a SIGSEGV handler, which exits 3. */
#include <signal.h>
#include <string.h>
#include <unistd.h>

static void on_segv(int sig) {
    (void)sig;
    _exit(3);
}

__attribute__((noinline)) static void crash(void) {
    *(volatile int *)0 = 1;
}

int main(int argc, char **argv) {
    if (argc > 1 && strcmp(argv[1], "handler") == 0) {
        struct sigaction sa;
        memset(&sa, 0, sizeof sa);
        sa.sa_handler = on_segv;
        sigaction(SIGSEGV, &sa, NULL);
    }
    crash();
    return 0;
}
