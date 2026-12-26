// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

/* Threads from a native C program (C1.2): pthread_create/join, a mutex,
 * a condition variable and thread-local storage. */
#include <pthread.h>
#include <semaphore.h>
#include <errno.h>
#include <stdio.h>
#include <time.h>

#define THREADS 4
#define ROUNDS 20000

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cond = PTHREAD_COND_INITIALIZER;
static long counter;
static int ready;
static __thread int mine;
static int fails;

static void check(int ok, const char *what) {
    printf("[c-threads] %s: %s\n", ok ? "ok" : "FAILED", what);
    if (!ok) fails++;
}

static sem_t permit;
static int inside;
static int visits;

static void *contend(void *arg) {
    (void)arg;
    for (int i = 0; i < 2000; i++) {
        int rc;
        do {
            rc = sem_wait(&permit);
        } while (rc == -1 && errno == EINTR);
        if (rc != 0) return (void *)1;
        int overlap = __atomic_exchange_n(&inside, 1, __ATOMIC_SEQ_CST);
        __atomic_fetch_add(&visits, 1, __ATOMIC_RELAXED);
        __atomic_store_n(&inside, 0, __ATOMIC_SEQ_CST);
        if (sem_post(&permit) || overlap) return (void *)1;
    }
    return NULL;
}

static void *work(void *arg) {
    mine = (int)(long)arg;
    for (int i = 0; i < ROUNDS; i++) {
        pthread_mutex_lock(&lock);
        counter++;
        pthread_mutex_unlock(&lock);
    }
    return (void *)(long)(mine * 10);
}

static void *waiter(void *arg) {
    (void)arg;
    pthread_mutex_lock(&lock);
    while (!ready) pthread_cond_wait(&cond, &lock);
    pthread_mutex_unlock(&lock);
    return (void *)7;
}

static void *sleep_long(void *arg) {
    (void)arg;
    struct timespec t = {600, 0};
    nanosleep(&t, NULL);
    return NULL;
}

int main(void) {
    /* Chromium uses an absolute monotonic deadline. A setter that reports
       success without modifying the attribute makes this wait spin. */
    pthread_condattr_t attrs;
    pthread_cond_t timed;
    clockid_t clock_id = CLOCK_REALTIME;
    int ok = !pthread_condattr_init(&attrs) &&
             !pthread_condattr_setclock(&attrs, CLOCK_MONOTONIC) &&
             !pthread_condattr_getclock(&attrs, &clock_id) &&
             clock_id == CLOCK_MONOTONIC;
    check(ok, "condition variable retains monotonic clock");
    if (ok && !pthread_cond_init(&timed, &attrs)) {
        pthread_condattr_destroy(&attrs);
        pthread_cond_signal(&timed);
        struct timespec until, after;
        pthread_mutex_lock(&lock);
        clock_gettime(CLOCK_MONOTONIC, &until);
        until.tv_nsec += 50000000;
        if (until.tv_nsec >= 1000000000) {
            until.tv_nsec -= 1000000000;
            until.tv_sec++;
        }
        int result = pthread_cond_timedwait(&timed, &lock, &until);
        clock_gettime(CLOCK_MONOTONIC, &after);
        pthread_mutex_unlock(&lock);
        check(result == ETIMEDOUT && (after.tv_sec > until.tv_sec ||
              (after.tv_sec == until.tv_sec && after.tv_nsec >= until.tv_nsec)),
              "monotonic timed wait does not expire early");
        pthread_cond_destroy(&timed);
    } else {
        check(0, "monotonic condition init");
    }
    pthread_t t[THREADS];
    mine = 99;
    int started = 1;
    for (long i = 0; i < THREADS; i++)
        if (pthread_create(&t[i], NULL, work, (void *)(i + 1)) != 0) started = 0;
    check(started, "pthread_create x4");
    long sum = 0;
    for (int i = 0; i < THREADS; i++) {
        void *r = 0;
        pthread_join(t[i], &r);
        sum += (long)r;
    }
    check(sum == 100, "pthread_join returns each value");
    check(counter == (long)THREADS * ROUNDS, "mutex: no lost increments");
    check(mine == 99, "thread-local variable is per thread");

    if (sem_init(&permit, 0, 1) == 0) {
        int count = 0, ok = 1;
        while (count < THREADS && !pthread_create(&t[count], NULL, contend, NULL))
            count++;
        for (int i = 0; i < count; i++) {
            void *result = NULL;
            if (pthread_join(t[i], &result) || result) ok = 0;
        }
        check(ok && visits == THREADS * 2000, "contended sem_wait acquires exactly once");
        sem_destroy(&permit);
    } else {
        check(0, "sem_init");
    }

    pthread_t w;
    pthread_create(&w, NULL, waiter, NULL);
    struct timespec nap = {0, 20 * 1000 * 1000};
    nanosleep(&nap, NULL);
    pthread_mutex_lock(&lock);
    ready = 1;
    pthread_cond_signal(&cond);
    pthread_mutex_unlock(&lock);
    void *r = 0;
    pthread_join(w, &r);
    check(r == (void *)7, "condition variable wakes a waiter");

    /* A thread still asleep must not keep the process alive after exit. */
    pthread_t sleeper;
    pthread_create(&sleeper, NULL, sleep_long, NULL);

    printf("[c-threads] %d failed\n", fails);
    return fails;
}
