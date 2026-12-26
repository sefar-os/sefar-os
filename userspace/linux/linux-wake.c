// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* How fast a waiting thread wakes when what it waits for happens: the
 * pattern of Firefox's processes and threads, which pass small messages
 * over sockets and pipes and wait for them in epoll, poll and futexes.
 * On Linux one round trip takes some microseconds.
 *
 * Each case passes a byte back and forth ROUNDS times and prints
 * "linux-wake: <case>: <microseconds> us per round trip", then
 * "linux-wake: all ok" if every case finished, and those that must not
 * wait for a timer tick (10 ms) took less than SLOW_US per round trip. */
#define _GNU_SOURCE
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define ROUNDS 100
/* A round trip this slow waited for a timer tick instead of being woken
 * (a slow emulator still does one in well under a millisecond). */
#define SLOW_US 3000

static int failures;

static long long now_us(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000LL + t.tv_nsec / 1000;
}

/* `timed`: fail if a round trip was as slow as a timer tick. */
static void report(const char *what, long long start, int done, int timed) {
    long long us = now_us() - start;
    if (done != ROUNDS) {
        printf("FAIL: %s: %d of %d round trips\n", what, done, ROUNDS);
        failures++;
        return;
    }
    printf("linux-wake: %s: %lld us per round trip (%d in %lld ms)\n", what, us / ROUNDS,
           ROUNDS, us / 1000);
    if (timed && us / ROUNDS >= SLOW_US) {
        printf("FAIL: %s: waited for the timer instead of being woken\n", what);
        failures++;
    }
}

/* Wait until fd is readable, the way `how` says, then read one byte. */
enum how { BLOCK, POLL, EPOLL };
static int wait_read(int fd, enum how how, int ep) {
    char c;
    if (how == POLL) {
        struct pollfd p = {.fd = fd, .events = POLLIN};
        if (poll(&p, 1, 5000) != 1) return -1;
    } else if (how == EPOLL) {
        struct epoll_event e;
        if (epoll_wait(ep, &e, 1, 5000) != 1) return -1;
    }
    return read(fd, &c, 1) == 1 ? 0 : -1;
}

static int epoll_on(int fd) {
    int ep = epoll_create1(0);
    struct epoll_event e = {.events = EPOLLIN, .data.fd = fd};
    epoll_ctl(ep, EPOLL_CTL_ADD, fd, &e);
    return ep;
}

/* Two processes, each waiting in turn: a ping-pong over two pipes or a
 * socket pair. */
static void ping_pong(const char *what, int sockets, enum how how) {
    /* The parent writes a[1] and reads b[0]; the child reads a[0] and
     * writes b[1]. A socket pair is both directions in one: the parent
     * uses s[0], the child s[1]. */
    int a[2], b[2];
    if (sockets) {
        int s[2];
        socketpair(AF_UNIX, SOCK_STREAM, 0, s);
        a[0] = s[1]; a[1] = s[0];
        b[0] = s[0]; b[1] = s[1];
    } else {
        pipe(a);
        pipe(b);
    }
    pid_t pid = fork();
    if (pid == 0) {
        int ep = how == EPOLL ? epoll_on(a[0]) : -1;
        for (int i = 0; i < ROUNDS; i++) {
            if (wait_read(a[0], how, ep) < 0 || write(b[1], "y", 1) != 1) _exit(1);
        }
        _exit(0);
    }
    int ep = how == EPOLL ? epoll_on(b[0]) : -1;
    long long start = now_us();
    int done = 0;
    for (; done < ROUNDS; done++) {
        if (write(a[1], "x", 1) != 1 || wait_read(b[0], how, ep) < 0) break;
    }
    report(what, start, done, 1);
    int st;
    waitpid(pid, &st, 0);
    close(a[0]); close(a[1]);
    if (!sockets) { close(b[0]); close(b[1]); }
    if (ep >= 0) close(ep);
}

/* Two threads of one process taking turns through a futex (a condition
 * variable). */
static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cv = PTHREAD_COND_INITIALIZER;
static int turn;

static void *cond_peer(void *arg) {
    (void)arg;
    for (int i = 0; i < ROUNDS; i++) {
        pthread_mutex_lock(&mu);
        while (turn != 1) pthread_cond_wait(&cv, &mu);
        turn = 0;
        pthread_cond_signal(&cv);
        pthread_mutex_unlock(&mu);
    }
    return 0;
}

static void futex_ping_pong(void) {
    pthread_t t;
    turn = 0;
    pthread_create(&t, 0, cond_peer, 0);
    long long start = now_us();
    int done = 0;
    for (; done < ROUNDS; done++) {
        pthread_mutex_lock(&mu);
        turn = 1;
        pthread_cond_signal(&cv);
        while (turn != 0) pthread_cond_wait(&cv, &mu);
        pthread_mutex_unlock(&mu);
    }
    report("futex (condition variable), two threads", start, done, 1);
    pthread_join(t, 0);
}

/* The sender keeps running: a thread waits in epoll on an eventfd while
 * the main thread signals it and then spins until it answers. The waiter
 * must be woken on another CPU, not when the sender gives up its own. */
static int efd;
static atomic_int answered;

static void *efd_waiter(void *arg) {
    (void)arg;
    int ep = epoll_on(efd);
    for (int i = 0; i < ROUNDS; i++) {
        struct epoll_event e;
        unsigned long long v;
        if (epoll_wait(ep, &e, 1, 5000) != 1 || read(efd, &v, 8) != 8) break;
        atomic_store(&answered, i + 1);
    }
    close(ep);
    return 0;
}

static void busy_sender(void) {
    pthread_t t;
    efd = eventfd(0, 0);
    atomic_store(&answered, 0);
    pthread_create(&t, 0, efd_waiter, 0);
    long long start = now_us();
    int done = 0;
    for (; done < ROUNDS; done++) {
        unsigned long long one = 1;
        if (write(efd, &one, 8) != 8) break;
        long long until = now_us() + 5000000;
        while (atomic_load(&answered) != done + 1 && now_us() < until) {
        }
        if (atomic_load(&answered) != done + 1) break;
    }
    /* Not timed: with one CPU the waiter runs only when the spinning
     * sender is preempted, at a timer tick. */
    report("eventfd + epoll, sender keeps running", start, done, 0);
    pthread_join(t, 0);
    close(efd);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    ping_pong("pipes, blocking read, two processes", 0, BLOCK);
    ping_pong("socket pair, poll, two processes", 1, POLL);
    ping_pong("socket pair, epoll, two processes", 1, EPOLL);
    futex_ping_pong();
    busy_sender();
    if (failures) return 1;
    printf("linux-wake: all ok\n");
    return 0;
}
