// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* Named Unix sockets, passing descriptors (SCM_RIGHTS) and memfd_create:
 * what a Wayland program and its compositor use to share a window. Plain
 * Linux C, built with musl; prints "linux-unix: all ok" at the end. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

static int fails;
#define CHECK(c, what)                                                     \
    do {                                                                   \
        if (!(c)) {                                                        \
            printf("FAIL %s (errno %d)\n", what, errno);                  \
            fails++;                                                       \
        }                                                                  \
    } while (0)

static struct sockaddr_un addr(const char *path) {
    struct sockaddr_un a;
    memset(&a, 0, sizeof a);
    a.sun_family = AF_UNIX;
    strcpy(a.sun_path, path);
    return a;
}

/* Send one byte with `n` descriptors. */
static int send_fds(int s, const int *fds, int n) {
    char byte = 'x';
    struct iovec iov = {&byte, 1};
    char ctl[CMSG_SPACE(sizeof(int) * 4)];
    struct msghdr m = {0};
    m.msg_iov = &iov;
    m.msg_iovlen = 1;
    m.msg_control = ctl;
    m.msg_controllen = CMSG_SPACE(sizeof(int) * n);
    struct cmsghdr *c = CMSG_FIRSTHDR(&m);
    c->cmsg_level = SOL_SOCKET;
    c->cmsg_type = SCM_RIGHTS;
    c->cmsg_len = CMSG_LEN(sizeof(int) * n);
    memcpy(CMSG_DATA(c), fds, sizeof(int) * n);
    return sendmsg(s, &m, 0);
}

/* Receive one byte; the descriptors go to `fds`, their count is returned
 * (-1 on error). `room` limits the control buffer. */
static int recv_fds(int s, int *fds, int room, int *flags) {
    char byte;
    struct iovec iov = {&byte, 1};
    char ctl[CMSG_SPACE(sizeof(int) * 4)];
    struct msghdr m = {0};
    m.msg_iov = &iov;
    m.msg_iovlen = 1;
    m.msg_control = ctl;
    m.msg_controllen = CMSG_LEN(sizeof(int) * room);
    if (recvmsg(s, &m, MSG_CMSG_CLOEXEC) != 1)
        return -1;
    *flags = m.msg_flags;
    int n = 0;
    for (struct cmsghdr *c = CMSG_FIRSTHDR(&m); c; c = CMSG_NXTHDR(&m, c))
        if (c->cmsg_level == SOL_SOCKET && c->cmsg_type == SCM_RIGHTS) {
            int k = (c->cmsg_len - CMSG_LEN(0)) / sizeof(int);
            memcpy(fds + n, CMSG_DATA(c), sizeof(int) * k);
            n += k;
        }
    return n;
}

int main(void) {
    const char *path = "/tmp/unix-test.sock";
    unlink(path);
    struct sockaddr_un a = addr(path);

    /* A server: bind creates the name, a socket file. */
    int srv = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    CHECK(srv >= 0, "socket");
    CHECK(bind(srv, (struct sockaddr *)&a, sizeof a) == 0, "bind");
    struct stat st;
    CHECK(stat(path, &st) == 0 && S_ISSOCK(st.st_mode), "the name is a socket");
    CHECK(open(path, O_RDONLY) < 0 && errno == ENXIO, "a socket cannot be opened");
    int other = socket(AF_UNIX, SOCK_STREAM, 0);
    CHECK(bind(other, (struct sockaddr *)&a, sizeof a) < 0 && errno == EADDRINUSE,
          "a name is bound once");
    /* Not listening yet: refused. */
    CHECK(connect(other, (struct sockaddr *)&a, sizeof a) < 0 && errno == ECONNREFUSED,
          "connect before listen");
    close(other);
    CHECK(listen(srv, 4) == 0, "listen");
    struct sockaddr_un got;
    socklen_t gl = sizeof got;
    CHECK(getsockname(srv, (struct sockaddr *)&got, &gl) == 0 && strcmp(got.sun_path, path) == 0,
          "getsockname");

    /* A client connects through a relative path and a symbolic link. */
    CHECK(symlink(path, "/tmp/unix-link") == 0, "symlink");
    CHECK(chdir("/tmp") == 0, "chdir");
    struct sockaddr_un rel = addr("unix-link");
    int cli = socket(AF_UNIX, SOCK_STREAM, 0);
    CHECK(connect(cli, (struct sockaddr *)&rel, sizeof rel) == 0, "connect");
    int con = accept4(srv, NULL, NULL, SOCK_CLOEXEC);
    CHECK(con >= 0, "accept");
    CHECK(write(cli, "hello", 5) == 5, "write");
    char buf[16] = {0};
    CHECK(read(con, buf, sizeof buf) == 5 && memcmp(buf, "hello", 5) == 0, "read");

    /* Shared memory: the client draws, the server sees it. */
    int mfd = memfd_create("window", MFD_CLOEXEC | MFD_ALLOW_SEALING);
    CHECK(mfd >= 0, "memfd_create");
    CHECK(ftruncate(mfd, 8192) == 0, "ftruncate");
    CHECK(fstat(mfd, &st) == 0 && st.st_size == 8192, "fstat size");
    unsigned char *mine = mmap(NULL, 8192, PROT_READ | PROT_WRITE, MAP_SHARED, mfd, 0);
    CHECK(mine != MAP_FAILED, "mmap memfd");
    mine[0] = 0xab;
    mine[5000] = 0xcd;
    int pfd[2];
    CHECK(pipe(pfd) == 0, "pipe");
    int two[2] = {mfd, pfd[1]};
    CHECK(send_fds(cli, two, 2) == 1, "sendmsg SCM_RIGHTS");
    int in[4], flags = 0;
    CHECK(recv_fds(con, in, 4, &flags) == 2 && flags == 0, "recvmsg SCM_RIGHTS");
    CHECK(fcntl(in[0], F_GETFD) == FD_CLOEXEC, "MSG_CMSG_CLOEXEC");
    unsigned char *theirs = mmap(NULL, 8192, PROT_READ | PROT_WRITE, MAP_SHARED, in[0], 0);
    CHECK(theirs != MAP_FAILED && theirs[0] == 0xab && theirs[5000] == 0xcd,
          "the same pages through the passed descriptor");
    theirs[1] = 0x42;
    CHECK(mine[1] == 0x42, "writes are shared both ways");
    /* The passed pipe end works. */
    CHECK(write(in[1], "p", 1) == 1, "write through passed pipe");
    CHECK(read(pfd[0], buf, 1) == 1 && buf[0] == 'p', "read the passed pipe");

    /* Growing keeps the pages already mapped. */
    CHECK(ftruncate(mfd, 3 * 4096) == 0, "grow");
    CHECK(mine[0] == 0xab && theirs[0] == 0xab, "old mappings stay valid");
    CHECK(pread(mfd, buf, 1, 5000) == 1 && buf[0] == (char)0xcd, "read the memfd");
    CHECK(fcntl(mfd, F_ADD_SEALS, F_SEAL_SHRINK) == 0, "seals accepted");

    /* Too small a control buffer: the extra descriptor is dropped. */
    CHECK(send_fds(cli, two, 2) == 1, "sendmsg again");
    CHECK(recv_fds(con, in, 1, &flags) == 1 && (flags & MSG_CTRUNC), "MSG_CTRUNC");
    /* Bad descriptors are refused. */
    int bad = 999;
    CHECK(send_fds(cli, &bad, 1) < 0 && errno == EBADF, "EBADF");

    /* Abstract names are refused; unlinked names refuse connections. */
    struct sockaddr_un ab = {AF_UNIX, "\0abstract"};
    int s3 = socket(AF_UNIX, SOCK_STREAM, 0);
    CHECK(bind(s3, (struct sockaddr *)&ab, sizeof ab) < 0, "abstract names refused");
    CHECK(unlink(path) == 0, "unlink the name");
    CHECK(connect(s3, (struct sockaddr *)&a, sizeof a) < 0 && errno == ENOENT,
          "connect after unlink");

    /* The peer closes: end of file. */
    close(cli);
    CHECK(read(con, buf, sizeof buf) == 0, "EOF after close");
    unlink("/tmp/unix-link");
    if (fails == 0)
        printf("linux-unix: all ok\n");
    return fails != 0;
}
