// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

/* Signals in a native C program (C1.2): a handler runs and returns,
 * a blocked signal waits until it is unblocked, pthread_kill reaches a
 * thread, and signalling another process is refused here. */
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static volatile sig_atomic_t got_usr1, got_usr2, got_thread;
static int fails;

static void check(int ok, const char *what) {
    printf("[c-signals] %s: %s\n", ok ? "ok" : "FAILED", what);
    if (!ok) fails++;
}

static void on_usr1(int n) { got_usr1 = n; }
static void on_usr2(int n) { (void)n; got_usr2++; }
static void on_thread(int n) { (void)n; got_thread = 1; }

static void *sleeper(void *arg) {
    (void)arg;
    for (int i = 0; i < 200 && !got_thread; i++) {
        struct timespec t = {0, 5 * 1000 * 1000};
        nanosleep(&t, NULL);
    }
    return NULL;
}

int main(void) {
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = on_usr1;
    check(sigaction(SIGUSR1, &sa, NULL) == 0, "sigaction");
    check(raise(SIGUSR1) == 0 && got_usr1 == SIGUSR1, "raise: the handler ran and returned");

    sa.sa_handler = on_usr2;
    sigaction(SIGUSR2, &sa, NULL);
    sigset_t set, old;
    sigemptyset(&set);
    sigaddset(&set, SIGUSR2);
    sigprocmask(SIG_BLOCK, &set, &old);
    kill(getpid(), SIGUSR2);
    sigset_t pend;
    sigpending(&pend);
    check(got_usr2 == 0 && sigismember(&pend, SIGUSR2), "blocked signal waits");
    sigprocmask(SIG_SETMASK, &old, NULL);
    getpid();
    check(got_usr2 == 1, "unblocked signal is delivered once");

    sa.sa_handler = on_thread;
    sigaction(SIGUSR1, &sa, NULL);
    pthread_t t;
    pthread_create(&t, NULL, sleeper, NULL);
    check(pthread_kill(t, SIGUSR1) == 0, "pthread_kill");
    pthread_join(t, NULL);
    check(got_thread == 1, "the thread's handler ran");

    check(kill(1, SIGTERM) != 0, "signalling init is refused");

    printf("[c-signals] %d failed\n", fails);
    return fails;
}
