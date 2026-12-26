// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* /proc and /sys as Linux programs read them. Prints "linux-procfs: all ok". */
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <string.h>
#include <unistd.h>

static int fails;
#define CHECK(c, what)                                                     \
    do {                                                                   \
        if (!(c)) {                                                        \
            printf("FAIL %s (errno %d)\n", what, errno);                  \
            fails++;                                                       \
        }                                                                  \
    } while (0)

static int slurp(const char *path, char *buf, int cap) {
    int fd = open(path, O_RDONLY);
    if (fd < 0)
        return -1;
    int n = read(fd, buf, cap - 1);
    close(fd);
    if (n >= 0)
        buf[n] = 0;
    return n;
}

int main(int argc, char **argv) {
    char buf[4096], want[64];
    (void)argc;
    CHECK(slurp("/proc/self/stat", buf, sizeof buf) > 0, "read stat");
    snprintf(want, sizeof want, "%d (linux-procfs) R %d ", getpid(), getppid());
    CHECK(strncmp(buf, want, strlen(want)) == 0, "stat: pid, name, state, parent");
    char link[256] = {0};
    CHECK(readlink("/proc/self/exe", link, sizeof link - 1) > 0 &&
              strcmp(link, "/bin/linux-procfs") == 0, "exe");
    snprintf(want, sizeof want, "%d", getpid());
    memset(link, 0, sizeof link);
    CHECK(readlink("/proc/self", link, sizeof link - 1) > 0 && strcmp(link, want) == 0,
          "/proc/self is a link to the pid");
    int n = slurp("/proc/self/cmdline", buf, sizeof buf);
    CHECK(n == (int)strlen(argv[0]) + 1 + 4 && strcmp(buf + strlen(argv[0]) + 1, "arg") == 0,
          "cmdline");
    CHECK(chdir("/tmp") == 0, "chdir");
    memset(link, 0, sizeof link);
    CHECK(readlink("/proc/self/cwd", link, sizeof link - 1) > 0 && strcmp(link, "/tmp") == 0,
          "cwd");
    CHECK(slurp("/proc/self/status", buf, sizeof buf) > 0 && strstr(buf, "Name:\tlinux-procfs"),
          "status");
    CHECK(slurp("/proc/meminfo", buf, sizeof buf) > 0 && strncmp(buf, "MemTotal:", 9) == 0 &&
              atol(buf + 9) > 1000, "meminfo");
    CHECK(slurp("/proc/cpuinfo", buf, sizeof buf) > 0 && strstr(buf, "processor\t: 0"), "cpuinfo");
    CHECK(slurp("/proc/sefar-net", buf, sizeof buf) > 0 && strstr(buf, "tcp: connects") &&
              strstr(buf, "wifi card: rx"),
          "sefar-net counters");
    CHECK(slurp("/sys/devices/system/cpu/online", buf, sizeof buf) > 0 && buf[0] == '0',
          "/sys cpu online");
    CHECK(sysconf(_SC_NPROCESSORS_ONLN) >= 1, "sysconf CPUs");
    /* The listing has us, our descriptors are listed. */
    DIR *d = opendir("/proc");
    int seen = 0;
    struct dirent *e;
    while (d && (e = readdir(d)))
        if (atoi(e->d_name) == getpid())
            seen = 1;
    CHECK(d && seen, "listed in /proc");
    if (d)
        closedir(d);
    memset(link, 0, sizeof link);
    CHECK(readlink("/proc/self/fd/1", link, sizeof link - 1) > 0, "fd link");
    /* Nothing can be written or created. */
    CHECK(open("/proc/meminfo", O_WRONLY) < 0, "read only");
    CHECK(mkdir("/proc/x", 0755) < 0, "no new entries");
    CHECK(open("/proc/999999/stat", O_RDONLY) < 0 && errno == ENOENT, "no such process");
    if (fails == 0)
        printf("linux-procfs: all ok\n");
    return fails != 0;
}
