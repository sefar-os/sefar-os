// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* A plain C program built for Linux with musl (static). Sefar OS runs it
 * unchanged through its Linux system-call interface. Kernel tests check
 * every line it prints. */
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/random.h>
#include <sys/stat.h>
#include <sys/utsname.h>
#include <time.h>
#include <unistd.h>

int main(int argc, char **argv) {
    printf("hello from C (musl) on Sefar OS: argc=%d", argc);
    for (int i = 1; i < argc; i++) printf(" %s", argv[i]);
    printf("\n");

    /* malloc: small blocks come from brk, a big one from mmap. */
    char *small = malloc(100), *big = malloc(4 << 20);
    if (!small || !big) { printf("malloc failed\n"); return 1; }
    memset(big, 'x', 4 << 20);
    strcpy(small, "heap ok");
    printf("%s, big block ok: %d\n", small, big[(4 << 20) - 1] == 'x');
    free(big);
    free(small);

    /* Files through open/write/read/close/stat/unlink. */
    int fd = open("/tmp/linux-hello.txt", O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (fd < 0) { printf("open for writing failed: %s\n", strerror(errno)); return 1; }
    dprintf(fd, "written by a Linux program\n");
    close(fd);
    FILE *f = fopen("/tmp/linux-hello.txt", "r");
    char line[64] = {0};
    if (!f || !fgets(line, sizeof line, f)) { printf("read back failed\n"); return 1; }
    fclose(f);
    struct stat st;
    stat("/tmp/linux-hello.txt", &st);
    printf("file: %s", line);
    printf("stat: size %ld, regular %d\n", (long)st.st_size, S_ISREG(st.st_mode));
    unlink("/tmp/linux-hello.txt");
    errno = 0;
    if (open("/tmp/linux-hello.txt", O_RDONLY) < 0)
        printf("after unlink: %s\n", strerror(errno)); /* errno lives in TLS */

    /* System information, time, randomness. */
    struct utsname u;
    uname(&u);
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    unsigned char r[8];
    getrandom(r, sizeof r, 0);
    printf("uname: %s %s, year>=2026: %d, pid>0: %d\n", u.sysname, u.machine,
           ts.tv_sec >= 1767225600, getpid() > 0);
    return 42;
}
