// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/eventfd.h>
#include <sys/epoll.h>
#include <unistd.h>
#include <sys/socket.h>
#include <bits/ucred.h>
#include <sys/syscall.h>
#include <netdb.h>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <fcntl.h>
#include <errno.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/uio.h>
#include <sys/wait.h>
extern void *worker(void *);
extern unsigned wait_value(void);
extern bool tls_dropped(void);

static void *check_stack_bounds(void *failure) {
    pthread_attr_t attr;
    void *base = NULL;
    size_t size = 0;
    if (pthread_getattr_np(pthread_self(), &attr)) return failure;
    int error = pthread_attr_getstack(&attr, &base, &size);
    pthread_attr_destroy(&attr);
    uintptr_t local = (uintptr_t)&attr;
    uintptr_t start = (uintptr_t)base;
    if (error || !start || size > UINTPTR_MAX - start ||
        local < start || local >= start + size) return failure;
    return NULL;
}

static int check_wakeup(void) {
    int poller = epoll_create1(0);
    int fd[2];
    const uint64_t tag = UINT64_C(0xa5612345f1000000);
    struct epoll_event events[2] = {0};
    if (poller < 0) return 5;
    for (int i = 0; i < 2; ++i) {
        fd[i] = eventfd(0, EFD_NONBLOCK);
        if (fd[i] < 0) return 6;
        struct epoll_event entry = {.events = EPOLLIN, .data.u64 = tag + i};
        if (epoll_ctl(poller, EPOLL_CTL_ADD, fd[i], &entry)) return 7;
        uint64_t value = i + 1;
        if (write(fd[i], &value, sizeof(value)) != sizeof(value)) return 8;
    }
    if (epoll_wait(poller, events, 2, 1000) != 2) return 9;
    for (int i = 0; i < 2; ++i) {
        uint64_t index = events[i].data.u64 - tag;
        uint64_t value = 0;
        if (index > 1 || !(events[i].events & EPOLLIN)) return 10;
        if (read(fd[index], &value, sizeof(value)) != sizeof(value) ||
            value != index + 1) return 11;
    }
    if (epoll_wait(poller, events, 2, 0) != 0) return 12;
    close(fd[0]);
    close(fd[1]);
    close(poller);
    puts("[Sefar] epoll + eventfd passed");
    return 0;
}

// Create the buffer after spawning so the child must obtain it through SCM_RIGHTS.
static int check_shared_buffer(bool receiver) {
    union {
        struct cmsghdr align;
        unsigned char bytes[CMSG_SPACE(sizeof(int))];
    } control = {0};
    char tag = 0;
    struct iovec io = {.iov_base = &tag, .iov_len = 1};
    struct msghdr msg = {.msg_iov = &io, .msg_iovlen = 1,
                         .msg_control = control.bytes,
                         .msg_controllen = sizeof(control.bytes)};
    if (receiver) {
        // Only the socket explicitly mapped to descriptor 0 may be present.
        for (int i = 1; i <= 4; ++i) {
            if (fcntl(i, F_GETFD) != -1 || errno != EBADF) _exit(48);
        }
        if (socket(AF_INET, SOCK_STREAM, 0) != -1 || errno != EACCES) _exit(49);
        if (syscall(__NR_spawn, 0L, 0L, 0L, 0L, 0L, 0L) != -1 ||
            errno != EACCES) _exit(50);
        if (open("/tmp/sefar-worker-write-test", O_CREAT | O_EXCL | O_WRONLY,
                 0600) != -1 || errno != EACCES) _exit(51);
        if (recvmsg(STDIN_FILENO, &msg, MSG_CMSG_CLOEXEC) != 1 ||
            tag != 'S' || (msg.msg_flags & MSG_CTRUNC)) _exit(22);
        struct cmsghdr *header = CMSG_FIRSTHDR(&msg);
        if (!header || header->cmsg_level != SOL_SOCKET ||
            header->cmsg_type != SCM_RIGHTS ||
            header->cmsg_len != CMSG_LEN(sizeof(int))) _exit(23);
        int received;
        memcpy(&received, CMSG_DATA(header), sizeof(received));
        if (fcntl(received, F_GETFD) != FD_CLOEXEC) _exit(24);
        uint32_t *pixels = mmap(NULL, 4096, PROT_READ | PROT_WRITE,
                                MAP_SHARED, received, 0);
        close(received);
        if (pixels == MAP_FAILED || pixels[0] != 0xff123456u) _exit(25);
        pixels[1023] = 0xffabcdefu;
        if (munmap(pixels, 4096)) _exit(26);
        _exit(0);
    }
    int sockets[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, sockets)) return 20;
    static const char path[] = "/lib/c-tests/sefar-runtime-test";
    static const char args[] = "sefar-runtime-test\0--receive";
    uint32_t mapping[2] = {(uint32_t)sockets[1], STDIN_FILENO};
    pid_t child = syscall(__NR_spawn_worker, path, sizeof(path) - 1, args,
                          sizeof(args), mapping, 1L);
    if (child < 0) {
        perror("Sefar spawn");
        return 21;
    }
    close(sockets[1]);
    int fd = syscall(__NR_memfd_create, "sefar-buffer", 1L, 0L, 0L, 0L, 0L);
    if (fd < 0 || ftruncate(fd, 4096)) return 27;
    volatile uint32_t *pixels = mmap(NULL, 4096, PROT_READ | PROT_WRITE,
                                    MAP_SHARED, fd, 0);
    if (pixels == MAP_FAILED) return 28;
    pixels[0] = 0xff123456u;
    int ro = syscall(__NR_fcntl, (long)fd, 0x5346L, 0L, 0L, 0L, 0L);
    if (ro < 0 || (fcntl(ro, F_GETFL) & O_ACCMODE) != O_RDONLY) return 52;
    if (mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, ro, 0) != MAP_FAILED ||
        errno != EACCES) return 53;
    void *view = mmap(NULL, 4096, PROT_READ, MAP_SHARED, ro, 0);
    close(ro);
    if (view == MAP_FAILED || *(volatile uint32_t *)view != pixels[0]) return 54;
    if (mprotect(view, 4096, PROT_READ | PROT_WRITE) != -1 || errno != EACCES)
        return 55;
    if (munmap(view, 4096)) return 56;
    puts("[Sefar] read-only shared view passed");
    tag = 'S';
    struct cmsghdr *header = CMSG_FIRSTHDR(&msg);
    header->cmsg_level = SOL_SOCKET;
    header->cmsg_type = SCM_RIGHTS;
    header->cmsg_len = CMSG_LEN(sizeof(fd));
    memcpy(CMSG_DATA(header), &fd, sizeof(fd));
    if (sendmsg(sockets[0], &msg, 0) != 1) return 29;
    close(fd);
    close(sockets[0]);
    int status;
    if (waitpid(child, &status, 0) != child || !WIFEXITED(status)) return 30;
    if (WEXITSTATUS(status)) return WEXITSTATUS(status);
    if (pixels[1023] != 0xffabcdefu || munmap((void *)pixels, 4096)) return 31;
    puts("[Sefar] cross-process shared buffer passed");
    puts("[Sefar] restricted worker checks passed");
    return 0;
}

static int check_spawn_map(void) {
    static const char path[] = "/lib/c-tests/sefar-runtime-test";
    static const char args[] = "sefar-runtime-test\0--unexpected";
    const uint32_t invalid[][2][2] = {
        {{1, 12}, {2, 12}},
        {{1, 1024}, {2, 11}},
        {{UINT32_MAX, 10}, {2, 11}},
    };
    const int errors[] = {EINVAL, EINVAL, EBADF};
    for (int i = 0; i < 3; ++i) {
        errno = 0;
        if (syscall(__NR_spawn_fds, path, sizeof(path) - 1, args,
                    sizeof(args), invalid[i], 2L) != -1 || errno != errors[i])
            return 32 + i;
    }
    puts("[Sefar] invalid spawn mappings rejected");
    return 0;
}

static int check_tcp_peek(void) {
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in addr = {.sin_family = AF_INET, .sin_port = htons(80)};
    if (fd < 0 || inet_pton(AF_INET, "127.0.0.1", &addr.sin_addr) != 1)
        return 40;
    if (connect(fd, (struct sockaddr *)&addr, sizeof(addr))) return 41;
    char first, second, consumed;
    if (recv(fd, &first, 1, MSG_PEEK | MSG_DONTWAIT) != -1 ||
        errno != EAGAIN) return 42;
    static const char request[] = "GET / HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n";
    if (write(fd, request, sizeof(request) - 1) != sizeof(request) - 1) return 43;
    if (recv(fd, &first, 1, MSG_PEEK) != 1 || first != 'H') return 44;
    struct iovec io = {.iov_base = &second, .iov_len = 1};
    struct msghdr msg = {.msg_iov = &io, .msg_iovlen = 1};
    if (recvmsg(fd, &msg, MSG_PEEK) != 1 || second != first) return 45;
    if (read(fd, &consumed, 1) != 1 || consumed != first) return 46;
    if (read(fd, &consumed, 1) != 1 || consumed != 'T') return 47;
    close(fd);
    puts("[Sefar] TCP MSG_PEEK passed");
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 2 && !strcmp(argv[1], "--unexpected")) return 35;
    int shared = check_shared_buffer(argc == 2 && !strcmp(argv[1], "--receive"));
    if (shared) return shared;
    int mappings = check_spawn_map();
    if (mappings) return mappings;
    char resolved[PATH_MAX];
    if (!realpath("/bin/.", resolved) || strcmp(resolved, "/bin")) return 36;
    if (!realpath("/lib/c-tests/./sefar-runtime-test", resolved) ||
        strcmp(resolved, "/lib/c-tests/sefar-runtime-test")) return 37;
    puts("[Sefar] file and directory realpath passed");
    uint64_t cpus = 0;
    if (syscall(__NR_sched_getaffinity, 0L, sizeof(cpus), &cpus, 0L, 0L, 0L)
            != sizeof(cpus) || !cpus) return 38;
    if (sysconf(_SC_NPROCESSORS_ONLN) != __builtin_popcountll(cpus) ||
        sysconf(_SC_NPROCESSORS_CONF) != __builtin_popcountll(cpus)) return 39;
    puts("[Sefar] processor count passed");
    pthread_t thread;
    void *result;
    if (check_stack_bounds(&thread)) return 70;
    if (pthread_create(&thread, NULL, check_stack_bounds, &result)) return 71;
    if (pthread_join(thread, &result) || result) return 72;
    puts("[Sefar] main and pthread stack bounds passed");
    puts("[Sefar Rust] start");
    if (pthread_create(&thread, NULL, worker, NULL)) return 1;
    if (wait_value() != 42) return 2;
    if (pthread_join(thread, NULL)) return 3;
    if (!tls_dropped()) return 4;
    puts("[Sefar Rust] HashMap, mutex, condvar, TLS passed");
    int code = check_wakeup();
    if (code) return code;
    int pair[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, pair)) return 13;
    struct ucred peer = {0};
    socklen_t len = sizeof(peer);
    if (getsockopt(pair[0], SOL_SOCKET, SO_PEERCRED, &peer, &len)) return 14;
    if (len != sizeof(peer) || peer.pid != getpid() ||
        peer.uid != geteuid() || peer.gid != getegid()) return 15;
    unsigned char short_buf[2] = {0, 0xa5};
    len = 1;
    if (getsockopt(pair[1], SOL_SOCKET, SO_PEERCRED, short_buf, &len) ||
        len != 1 || short_buf[1] != 0xa5) return 16;
    close(pair[0]);
    close(pair[1]);
    puts("[Sefar] SO_PEERCRED passed");
    uint64_t info[14] = {0};
    info[13] = 0x1234;
    if (syscall(__NR_netinfo, info, 0L, 0L, 0L, 0L, 0L) ||
        info[13] != 0x1234 || info[3] > UINT32_MAX) return 17;
    struct addrinfo *address = NULL;
    if (getaddrinfo("127.0.0.1", NULL, NULL, &address) || !address) return 18;
    if (address->ai_family != AF_INET) return 19;
    freeaddrinfo(address);
    puts("[Sefar] NETINFO and numeric address passed");
    return check_tcp_peek();
}
