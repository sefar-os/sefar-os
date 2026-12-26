// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

/* Short waits from a native C program, on Sefar's own system calls: none
 * ends early, nor only at the next 10 ms timer tick, and the clock moves in
 * small steps. */
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <semaphore.h>
#include <stdio.h>
#include <sys/epoll.h>
#include <sys/select.h>
#include <time.h>
#include <unistd.h>

static int fails;

static void check(int ok, const char *what, long long best, long long least) {
    printf("[c-waits] %s: %s (best %lld us, shortest %lld)\n", ok ? "ok" : "FAILED", what,
           best, least);
    if (!ok) fails++;
}

static long long us_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000LL + t.tv_nsec / 1000;
}

/* `us` from now on `clock`. */
static struct timespec in(clockid_t clock, long us) {
    struct timespec t;
    clock_gettime(clock, &t);
    t.tv_nsec += us * 1000;
    if (t.tv_nsec >= 1000000000L) {
        t.tv_nsec -= 1000000000L;
        t.tv_sec++;
    }
    return t;
}

static void by_nanosleep(long us) {
    struct timespec t = {0, us * 1000};
    nanosleep(&t, NULL);
}
static void by_poll(long us) {
    poll(NULL, 0, us / 1000);
}
static void by_select(long us) {
    struct timeval t = {0, us};
    select(0, NULL, NULL, NULL, &t);
}
static int epfd;
static void by_epoll(long us) {
    struct epoll_event e;
    epoll_wait(epfd, &e, 1, us / 1000);
}
static sem_t never;
static void by_semaphore(long us) {
    struct timespec t = in(CLOCK_REALTIME, us);
    while (sem_timedwait(&never, &t) != 0 && errno == EINTR) {}
}
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cond;
static void by_condition(long us) {
    struct timespec t = in(CLOCK_MONOTONIC, us);
    pthread_mutex_lock(&lock);
    while (pthread_cond_timedwait(&cond, &lock, &t) == 0) {}
    pthread_mutex_unlock(&lock);
}

/* Twenty waits in a row, each beginning as the last one ends: at a tick
 * every one of them would take 10 ms. An emulator adds what it likes to
 * some, so the best counts. */
static void try(const char *what, void (*wait)(long), long us) {
    char name[80];
    long long best = 1000000, least = 1000000;
    for (int i = 0; i < 20; i++) {
        long long start = us_now();
        wait(us);
        long long took = us_now() - start;
        if (took < least) least = took;
        if (took >= us && took < best) best = took;
    }
    snprintf(name, sizeof name, "%s, %ld us", what, us);
    check(least >= us && best < us + 3000, name, best, least);
}

int main(void) {
    long long start = us_now(), last = start, steps = 0;
    while (last < start + 20000) {
        long long now = us_now();
        steps += now > last;
        last = now;
    }
    check(steps > 40, "the clock moves in small steps", 20000 / (steps ? steps : 1), 0);

    pthread_condattr_t attr;
    pthread_condattr_init(&attr);
    pthread_condattr_setclock(&attr, CLOCK_MONOTONIC);
    pthread_cond_init(&cond, &attr);
    sem_init(&never, 0, 0);
    epfd = epoll_create1(0);

    try("nanosleep", by_nanosleep, 400);
    try("nanosleep", by_nanosleep, 3000);
    try("poll", by_poll, 3000);
    try("select", by_select, 3000);
    try("epoll_wait", by_epoll, 3000);
    try("sem_timedwait", by_semaphore, 3000);
    try("pthread_cond_timedwait", by_condition, 400);
    try("pthread_cond_timedwait", by_condition, 3000);
    printf("[c-waits] %d failed\n", fails);
    return fails != 0;
}
