// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// Shared file pages (page cache, docs/memory-performance-plan.md stage C2).
// Usage: linux-pagecache FILE (a file on ext2 the test may change).
// Prints "linux-pagecache: all ok".
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

static int fails;
#define CHECK(c, what) do { if (!(c)) { printf("FAIL: %s\n", what); fails++; } } while (0)

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    int fd = open(argv[1], O_RDWR);
    if (fd < 0) { printf("FAIL: open\n"); return 1; }
    struct stat st;
    fstat(fd, &st);
    long n = st.st_size, P = 4096;
    long len = (n + P - 1) / P * P + 2 * P; // two pages past the end
    char *want = malloc(n);
    pread(fd, want, n, 0);

    char *a = mmap(0, len, PROT_READ, MAP_PRIVATE, fd, 0);
    char *b = mmap(0, len, PROT_READ, MAP_PRIVATE, fd, 0);
    CHECK(a != MAP_FAILED && b != MAP_FAILED, "two read-only mappings");
    CHECK(memcmp(a, want, n) == 0 && memcmp(b, want, n) == 0, "mappings hold the file");
    int zero = 1;
    for (long i = n; i < len; i++) zero &= a[i] == 0;
    CHECK(zero, "past the end of the file reads zeros");

    // A writable private mapping: its writes stay its own.
    char *w = mmap(0, len, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
    w[0] ^= 0x5a;
    w[P + 7] ^= 0x5a;
    CHECK(a[0] == want[0] && b[P + 7] == want[P + 7], "private writes do not reach other mappings");
    char c0;
    pread(fd, &c0, 1, 0);
    CHECK(c0 == want[0], "private writes do not reach the file");

    // mprotect makes a shared page writable: it gets its own copy.
    CHECK(mprotect(a, P, PROT_READ | PROT_WRITE) == 0, "mprotect to read-write");
    a[100] ^= 0x33;
    CHECK(b[100] == want[100], "a write after mprotect stays in that mapping");

    // madvise(DONTNEED) on one mapping leaves the others alone.
    madvise(b, P, MADV_DONTNEED);
    char *c = mmap(0, len, PROT_READ, MAP_PRIVATE, fd, 0);
    CHECK(memcmp(c, want, n) == 0, "a new mapping still holds the file after madvise");

    // fork: the child's writes stay in the child.
    pid_t k = fork();
    if (k == 0) {
        w[2 * P] ^= 1;
        _exit(w[2 * P] != (want[2 * P] ^ 1));
    }
    int s = -1;
    waitpid(k, &s, 0);
    CHECK(WIFEXITED(s) && WEXITSTATUS(s) == 0, "the child writes its copy");
    CHECK(w[2 * P] == want[2 * P] && c[2 * P] == want[2 * P], "the parent keeps its pages");

    // The file changes: new mappings see the change.
    char x = want[10] ^ 0x7f;
    pwrite(fd, &x, 1, 10);
    char *d = mmap(0, len, PROT_READ, MAP_PRIVATE, fd, 0);
    CHECK(d[10] == x, "a mapping made after a write sees it");

    if (fails) { printf("linux-pagecache: failed\n"); return 1; }
    printf("linux-pagecache: all ok\n");
    return 0;
}
