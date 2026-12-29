// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

/* Files, directories and time from a native C program (C1.2). */
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

static int fails;
static void check(int ok, const char *what) {
    printf("[c-files] %s: %s\n", ok ? "ok" : "FAILED", what);
    if (!ok) fails++;
}

/* Several threads make the same new files: each file is one thread's. */
static const char *folder;
static atomic_int made, errors;
static void *maker(void *arg) {
    (void)arg;
    for (int i = 0; i < 40; i++) {
        char name[64];
        snprintf(name, sizeof name, "%s/lock-%d", folder, i);
        int fd = open(name, O_CREAT | O_EXCL | O_WRONLY, 0600);
        if (fd >= 0) { made++; close(fd); }
        else if (errno != EEXIST) errors++;
    }
    return NULL;
}

static void new_files(const char *where) {
    char name[64], what[96];
    folder = where;
    made = errors = 0;
    pthread_t t[4];
    for (int i = 0; i < 4; i++) pthread_create(&t[i], NULL, maker, NULL);
    for (int i = 0; i < 4; i++) pthread_join(t[i], NULL);
    snprintf(what, sizeof what, "O_EXCL in %s: 40 files, each made once", where);
    check(made == 40 && errors == 0, what);
    snprintf(name, sizeof name, "%s/lock-0", where);
    int fd = open(name, O_CREAT | O_WRONLY, 0600);
    snprintf(what, sizeof what, "without O_EXCL %s opens a file that is there", where);
    check(fd >= 0, what);
    close(fd);
    for (int i = 0; i < 40; i++) {
        snprintf(name, sizeof name, "%s/lock-%d", where, i);
        unlink(name);
    }
}

int main(void) {
    const char *dir = "/tmp/c-files", *path = "/tmp/c-files/a.txt";
    check(mkdir(dir, 0755) == 0, "mkdir");
    int fd = open(path, O_CREAT | O_RDWR | O_TRUNC, 0644);
    check(fd >= 0, "open O_CREAT");
    check(write(fd, "hello sefar", 11) == 11, "write");
    check(lseek(fd, 6, SEEK_SET) == 6, "lseek");
    char buf[16] = {0};
    check(read(fd, buf, 5) == 5 && memcmp(buf, "sefar", 5) == 0, "read after lseek");
    struct stat st;
    check(fstat(fd, &st) == 0 && st.st_size == 11 && S_ISREG(st.st_mode), "fstat size 11");
    check(close(fd) == 0, "close");

    FILE *f = fopen(path, "a");
    check(f && fputs(" and C", f) >= 0 && fclose(f) == 0, "fopen append, fputs");
    f = fopen(path, "r");
    char line[64] = {0};
    check(f && fgets(line, sizeof line, f) && strcmp(line, "hello sefar and C") == 0, "fgets");
    if (f) fclose(f);

    check(stat(path, &st) == 0 && st.st_size == 17, "stat");
    DIR *d = opendir(dir);
    int seen = 0;
    struct dirent *e;
    while (d && (e = readdir(d))) if (strcmp(e->d_name, "a.txt") == 0) seen = 1;
    if (d) closedir(d);
    check(seen, "opendir/readdir finds a.txt");

    new_files(dir);
    if (access("/disk", W_OK) == 0) new_files("/disk"); /* FAT */
    if (access("/data", W_OK) == 0) new_files("/data"); /* ext2 */
    const char *nowhere = "/tmp/c-files/nowhere", *link = "/tmp/c-files/link";
    if (symlink(nowhere, link) == 0) { /* not for native programs yet */
        fd = open(link, O_CREAT | O_EXCL | O_WRONLY, 0600);
        check(fd < 0 && errno == EEXIST, "O_EXCL does not go through a symbolic link");
        check(access(nowhere, F_OK) != 0, "nor makes what the link names");
        check(unlink(link) == 0, "unlink takes the link");
    }

    check(chdir(dir) == 0, "chdir");
    char cwd[64];
    check(getcwd(cwd, sizeof cwd) && strcmp(cwd, dir) == 0, "getcwd");
    check(access("a.txt", R_OK) == 0, "relative path");
    check(unlink(path) == 0 && access(path, F_OK) != 0, "unlink");
    check(chdir("/") == 0 && rmdir(dir) == 0, "rmdir");

    struct timespec t0, t1;
    check(clock_gettime(CLOCK_MONOTONIC, &t0) == 0, "clock_gettime");
    struct timespec nap = {0, 50 * 1000 * 1000};
    nanosleep(&nap, NULL);
    clock_gettime(CLOCK_MONOTONIC, &t1);
    long ms = (t1.tv_sec - t0.tv_sec) * 1000 + (t1.tv_nsec - t0.tv_nsec) / 1000000;
    check(ms >= 45 && ms < 1000, "nanosleep 50 ms");
    check(time(NULL) > 1700000000, "time() is after 2023");

    printf("[c-files] %d failed\n", fails);
    return fails;
}
