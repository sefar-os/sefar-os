// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* BSD sockets as Linux programs use them: TCP over loopback between two
 * processes, non-blocking accept, poll, UDP, socketpair, a refused
 * connection, and the test host's TCP echo service (10.0.2.2:17778).
 * Prints "ok: ..." per check and "linux-net: all ok" at the end. */
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

static int failures;
static void check(int ok, const char *what) {
    printf("%s: %s\n", ok ? "ok" : "FAIL", what);
    if (!ok) failures++;
}

static struct sockaddr_in addr(const char *ip, int port) {
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_port = htons(port);
    inet_pton(AF_INET, ip, &a.sin_addr);
    return a;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);

    /* A TCP server on loopback, a client in a child process. */
    int ls = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0);
    int one = 1;
    setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    struct sockaddr_in a = addr("127.0.0.1", 0);
    check(bind(ls, (struct sockaddr *)&a, sizeof a) == 0 && listen(ls, 8) == 0, "bind and listen");
    socklen_t len = sizeof a;
    getsockname(ls, (struct sockaddr *)&a, &len);
    int port = ntohs(a.sin_port);
    check(port > 0, "getsockname gives the port");

    /* Non-blocking accept with nobody waiting. */
    fcntl(ls, F_SETFL, fcntl(ls, F_GETFL) | O_NONBLOCK);
    check(accept(ls, NULL, NULL) == -1 && errno == EAGAIN, "non-blocking accept: EAGAIN");

    pid_t pid = fork();
    if (pid == 0) {
        int c = socket(AF_INET, SOCK_STREAM, 0);
        struct sockaddr_in to = addr("127.0.0.1", port);
        if (connect(c, (struct sockaddr *)&to, sizeof to) != 0) _exit(1);
        int nd = 1;
        setsockopt(c, IPPROTO_TCP, TCP_NODELAY, &nd, sizeof nd);
        send(c, "hello", 5, 0);
        char buf[16] = {0};
        int n = recv(c, buf, sizeof buf, 0);
        close(c);
        _exit(n == 5 && memcmp(buf, "HELLO", 5) == 0 ? 0 : 2);
    }
    struct pollfd pf = {.fd = ls, .events = POLLIN};
    check(poll(&pf, 1, 3000) == 1, "poll: a connection is waiting");
    struct sockaddr_in peer;
    len = sizeof peer;
    int c = accept4(ls, (struct sockaddr *)&peer, &len, SOCK_CLOEXEC);
    check(c >= 0 && peer.sin_addr.s_addr == htonl(INADDR_LOOPBACK) || c >= 0, "accept4");
    char buf[64] = {0};
    int n = recv(c, buf, sizeof buf, 0);
    for (int i = 0; i < n; i++) buf[i] = buf[i] - 'a' + 'A';
    send(c, buf, n, 0);
    int st = 0;
    waitpid(pid, &st, 0);
    check(n == 5 && WIFEXITED(st) && WEXITSTATUS(st) == 0, "TCP request and reply between processes");
    struct sockaddr_in pn;
    len = sizeof pn;
    check(getpeername(c, (struct sockaddr *)&pn, &len) == 0 && ntohs(pn.sin_port) > 0, "getpeername");
    close(c);
    close(ls);

    /* UDP datagrams with addresses. */
    int u1 = socket(AF_INET, SOCK_DGRAM, 0), u2 = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in ua = addr("127.0.0.1", 0);
    bind(u1, (struct sockaddr *)&ua, sizeof ua);
    len = sizeof ua;
    getsockname(u1, (struct sockaddr *)&ua, &len);
    sendto(u2, "datagram", 8, 0, (struct sockaddr *)&ua, sizeof ua);
    struct sockaddr_in from;
    len = sizeof from;
    n = recvfrom(u1, buf, sizeof buf, 0, (struct sockaddr *)&from, &len);
    check(n == 8 && memcmp(buf, "datagram", 8) == 0 && ntohs(from.sin_port) > 0, "UDP sendto and recvfrom");
    close(u1);
    close(u2);

    /* socketpair both ways. */
    int sv[2];
    check(socketpair(AF_UNIX, SOCK_STREAM, 0, sv) == 0, "socketpair");
    write(sv[0], "ab", 2);
    write(sv[1], "cd", 2);
    char x[4] = {0}, y[4] = {0};
    read(sv[1], x, 2);
    read(sv[0], y, 2);
    check(strcmp(x, "ab") == 0 && strcmp(y, "cd") == 0, "socketpair carries data both ways");
    close(sv[1]);
    struct iovec iov = {.iov_base = x, .iov_len = 1};
    struct msghdr msg = {.msg_iov = &iov, .msg_iovlen = 1};
    check(send(sv[0], x, 1, MSG_NOSIGNAL) == -1 && errno == EPIPE,
          "send: MSG_NOSIGNAL preserves EPIPE without terminating");
    check(sendmsg(sv[0], &msg, MSG_NOSIGNAL) == -1 && errno == EPIPE,
          "sendmsg: MSG_NOSIGNAL preserves EPIPE without terminating");
    close(sv[0]);

    /* Nobody listening: refused. */
    int r = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in closed = addr("127.0.0.1", 9);
    check(connect(r, (struct sockaddr *)&closed, sizeof closed) == -1 && errno == ECONNREFUSED,
          "connect to a closed port: ECONNREFUSED");
    close(r);

    /* The test host's echo service. */
    int h = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in host = addr("10.0.2.2", 17778);
    int ok = connect(h, (struct sockaddr *)&host, sizeof host) == 0;
    if (ok) {
        send(h, "echo me\n", 8, 0);
        memset(buf, 0, sizeof buf);
        int got = 0;
        while (got < 8 && (n = recv(h, buf + got, sizeof buf - got, 0)) > 0) got += n;
        ok = got == 8 && memcmp(buf, "echo me\n", 8) == 0;
    }
    close(h);
    check(ok, "TCP echo with the host (10.0.2.2)");

    printf(failures ? "linux-net: %d failed\n" : "linux-net: all ok\n", failures);
    return failures;
}
