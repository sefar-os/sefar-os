// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* Futex timeouts as Linux gives them, asked for the way glibc asks:
 * pthread_cond_timedwait, sem_timedwait and pthread_mutex_timedlock all
 * end in FUTEX_WAIT_BITSET with an absolute time. FUTEX_WAIT takes a
 * relative time; FUTEX_WAIT_BITSET an absolute one on CLOCK_MONOTONIC, or
 * on CLOCK_REALTIME with FUTEX_CLOCK_REALTIME. Also the bitset rules (a
 * bitset of 0 is invalid; FUTEX_WAKE_BITSET wakes only the waiters whose
 * bitset shares a bit with its own) and invalid times.
 *
 * musl's own timed waits pass a relative time to FUTEX_WAIT, so this
 * program makes the system calls itself. A watchdog thread wakes a wait
 * still running after WATCHDOG_MS, so a wrong timeout fails instead of
 * hanging. Threads get small stacks: the kernel gives a stack all its
 * memory at once (Linux only the pages touched), and the tests run with
 * 256 MiB. Prints "linux-futex: <case>: ok" or "FAIL: <case>: ...", then
 * "linux-futex: all ok". */
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <sched.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

/* From Linux's include/uapi/linux/futex.h. */
#define F_WAIT 0
#define F_WAKE 1
#define F_WAIT_BITSET 9
#define F_WAKE_BITSET 10
#define F_PRIVATE 128
#define F_CLOCK_REALTIME 256
#define MATCH_ANY 0xffffffff

#define WATCHDOG_MS 1500
/* A 200 ms timeout must end between these: a timer tick is 10 ms, and a
 * slow emulator adds a little. */
#define LOW_MS 150
#define HIGH_MS 600

static int failures;
static _Atomic int word;       /* every wait is on it; it stays 0 */
static _Atomic int generation; /* moves on when a case ends */

static long futex(_Atomic int *addr, int op, int val, const struct timespec *ts,
                  unsigned val3) {
    return syscall(SYS_futex, addr, op, val, ts, NULL, val3);
}

static long long ms_on(clockid_t clock) {
    struct timespec t;
    clock_gettime(clock, &t);
    return t.tv_sec * 1000LL + t.tv_nsec / 1000000;
}

/* The time `delta_ms` from now on `clock`. */
/* A time delta_ms from now on that clock. A clock younger than a negative
 * delta (MONOTONIC just after boot) gives its zero: still in the past, and a
 * valid timespec, where a negative one would be EINVAL. */
static struct timespec at(clockid_t clock, long long delta_ms) {
    struct timespec t;
    clock_gettime(clock, &t);
    long long ns = (long long)t.tv_sec * 1000000000LL + t.tv_nsec + delta_ms * 1000000LL;
    if (ns < 0)
        ns = 0;
    t.tv_sec = ns / 1000000000LL;
    t.tv_nsec = ns % 1000000000LL;
    return t;
}

/* Start a thread with a 64 KiB stack; without it the test cannot go on. */
static void start(pthread_t *t, void *(*fn)(void *), void *arg) {
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setstacksize(&attr, 64 * 1024);
    int r = pthread_create(t, &attr, fn, arg);
    pthread_attr_destroy(&attr);
    if (r != 0) {
        printf("FAIL: could not start a thread: %s\n", strerror(r));
        exit(1);
    }
}

static void *watchdog(void *arg) {
    int gen = (int)(intptr_t)arg;
    struct timespec nap = {WATCHDOG_MS / 1000, (WATCHDOG_MS % 1000) * 1000000L};
    nanosleep(&nap, NULL);
    if (atomic_load(&generation) == gen)
        futex(&word, F_WAKE | F_PRIVATE, 1, NULL, 0);
    return NULL;
}

/* Wake the coming wait if it still runs after WATCHDOG_MS. */
static void guard(void) {
    pthread_t t;
    start(&t, watchdog, (void *)(intptr_t)atomic_load(&generation));
    pthread_detach(t);
}

static void end_case(void) {
    atomic_fetch_add(&generation, 1);
}

static void ok(const char *what) {
    printf("linux-futex: %s: ok\n", what);
}

static void fail(const char *what, const char *why) {
    printf("FAIL: %s: %s\n", what, why);
    failures++;
}

static const char *result(long r, int err) {
    static char buf[64];
    if (r == -1)
        snprintf(buf, sizeof buf, "error %s", strerror(err));
    else
        snprintf(buf, sizeof buf, "%ld (woken)", r);
    return buf;
}

/* A wait that must time out after about 200 ms. */
static void timeout_case(const char *what, int op, const struct timespec *ts) {
    guard();
    long long start = ms_on(CLOCK_MONOTONIC);
    long r = futex(&word, op, 0, ts, MATCH_ANY);
    int err = errno;
    long long ms = ms_on(CLOCK_MONOTONIC) - start;
    end_case();
    char why[160];
    if (r == -1 && err == ETIMEDOUT && ms >= LOW_MS && ms <= HIGH_MS) {
        printf("linux-futex: %s: ok (%lld ms)\n", what, ms);
        return;
    }
    snprintf(why, sizeof why, "%s after %lld ms; want a timeout after about 200 ms",
             result(r, err), ms);
    fail(what, why);
}

/* A call that must fail at once with `want`. */
static void error_case(const char *what, int op, int val, const struct timespec *ts,
                       unsigned val3, int want) {
    guard();
    long r = futex(&word, op, val, ts, val3);
    int err = errno;
    end_case();
    if (r == -1 && err == want) {
        ok(what);
        return;
    }
    char why[160];
    snprintf(why, sizeof why, "%s; want error %s", result(r, err), strerror(want));
    fail(what, why);
}

/* An absolute time already past: a timeout at once. */
static void past_case(void) {
    const char *what = "FUTEX_WAIT_BITSET, CLOCK_MONOTONIC one second ago";
    struct timespec ts = at(CLOCK_MONOTONIC, -1000);
    guard();
    long long start = ms_on(CLOCK_MONOTONIC);
    long r = futex(&word, F_WAIT_BITSET | F_PRIVATE, 0, &ts, MATCH_ANY);
    int err = errno;
    long long ms = ms_on(CLOCK_MONOTONIC) - start;
    end_case();
    if (r == -1 && err == ETIMEDOUT && ms < 100) {
        ok(what);
        return;
    }
    char why[160];
    snprintf(why, sizeof why, "%s after %lld ms; want a timeout at once", result(r, err), ms);
    fail(what, why);
}

static _Atomic int ready;
static long waiter_r;
static int waiter_err;

static void *bitset_waiter(void *arg) {
    (void)arg;
    struct timespec ts = at(CLOCK_MONOTONIC, 3000);
    atomic_store(&ready, 1);
    waiter_r = futex(&word, F_WAIT_BITSET | F_PRIVATE, 0, &ts, 1);
    waiter_err = errno;
    return NULL;
}

/* A waiter with bitset 1: a wake with bitset 2 passes it by, one with
 * bitset 1 wakes it. */
static void bitset_case(void) {
    const char *what = "FUTEX_WAKE_BITSET wakes only matching waiters";
    pthread_t t;
    atomic_store(&ready, 0);
    start(&t, bitset_waiter, NULL);
    while (!atomic_load(&ready))
        sched_yield();
    struct timespec nap = {0, 100000000}; /* let it reach the wait */
    nanosleep(&nap, NULL);
    long other = futex(&word, F_WAKE_BITSET | F_PRIVATE, 1, NULL, 2);
    long same = futex(&word, F_WAKE_BITSET | F_PRIVATE, 1, NULL, 1);
    guard();
    pthread_join(t, NULL);
    end_case();
    if (other == 0 && same == 1 && waiter_r == 0) {
        ok(what);
        return;
    }
    char why[200];
    snprintf(why, sizeof why,
             "a wake with bitset 2 woke %ld (want 0), one with bitset 1 woke %ld (want 1); "
             "the waiter got %s",
             other, same, result(waiter_r, waiter_err));
    fail(what, why);
}

static void *waker(void *arg) {
    (void)arg;
    struct timespec nap = {0, 50000000};
    nanosleep(&nap, NULL);
    /* Until the wait has begun and one waiter is woken. */
    for (int i = 0; i < 100; i++) {
        if (futex(&word, F_WAKE | F_PRIVATE, 1, NULL, 0) == 1)
            break;
        struct timespec again = {0, 20000000};
        nanosleep(&again, NULL);
    }
    return NULL;
}

/* A wait with a far timeout ends when another thread wakes it. */
static void wake_case(void) {
    const char *what = "FUTEX_WAIT_BITSET ends when woken";
    struct timespec ts = at(CLOCK_MONOTONIC, 5000);
    pthread_t t;
    start(&t, waker, NULL);
    guard();
    long long start = ms_on(CLOCK_MONOTONIC);
    long r = futex(&word, F_WAIT_BITSET | F_PRIVATE, 0, &ts, MATCH_ANY);
    int err = errno;
    long long ms = ms_on(CLOCK_MONOTONIC) - start;
    end_case();
    pthread_join(t, NULL);
    if (r == 0 && ms < 1000) {
        printf("linux-futex: %s: ok (%lld ms)\n", what, ms);
        return;
    }
    char why[160];
    snprintf(why, sizeof why, "%s after %lld ms; want woken after about 50 ms", result(r, err),
             ms);
    fail(what, why);
}

int main(void) {
    struct timespec rel = {0, 200000000};
    timeout_case("FUTEX_WAIT, 200 ms (relative)", F_WAIT | F_PRIVATE, &rel);
    timeout_case("FUTEX_WAIT|FUTEX_CLOCK_REALTIME, 200 ms (relative)",
                 F_WAIT | F_PRIVATE | F_CLOCK_REALTIME, &rel);
    struct timespec mono = at(CLOCK_MONOTONIC, 200);
    timeout_case("FUTEX_WAIT_BITSET, CLOCK_MONOTONIC now + 200 ms (absolute)",
                 F_WAIT_BITSET | F_PRIVATE, &mono);
    struct timespec real = at(CLOCK_REALTIME, 200);
    timeout_case("FUTEX_WAIT_BITSET|FUTEX_CLOCK_REALTIME, CLOCK_REALTIME now + 200 ms (absolute)",
                 F_WAIT_BITSET | F_PRIVATE | F_CLOCK_REALTIME, &real);
    past_case();

    struct timespec bad_ns = {0, 1000000000};
    struct timespec bad_sec = {-1, 0};
    error_case("FUTEX_WAIT_BITSET with bitset 0", F_WAIT_BITSET | F_PRIVATE, 0, NULL, 0,
               EINVAL);
    error_case("FUTEX_WAKE_BITSET with bitset 0", F_WAKE_BITSET | F_PRIVATE, 1, NULL, 0, EINVAL);
    error_case("FUTEX_WAIT_BITSET, tv_nsec of one second", F_WAIT_BITSET | F_PRIVATE, 0, &bad_ns,
               MATCH_ANY, EINVAL);
    error_case("FUTEX_WAIT_BITSET, negative tv_sec", F_WAIT_BITSET | F_PRIVATE, 0, &bad_sec,
               MATCH_ANY, EINVAL);
    error_case("FUTEX_WAIT_BITSET, value differs", F_WAIT_BITSET | F_PRIVATE, 1, NULL, MATCH_ANY,
               EAGAIN);
    error_case("FUTEX_WAKE|FUTEX_CLOCK_REALTIME", F_WAKE | F_PRIVATE | F_CLOCK_REALTIME, 1, NULL,
               0, ENOSYS);

    bitset_case();
    wake_case();

    if (failures) {
        printf("linux-futex: %d failed\n", failures);
        return 1;
    }
    printf("linux-futex: all ok\n");
    return 0;
}
