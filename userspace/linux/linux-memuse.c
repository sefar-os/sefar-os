// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* Memory a Linux program maps against memory it touches, as the kernel
 * counts it (/proc/sefar-mem): maps 32 MiB, touches 1 MiB of it, maps a
 * file and reads a byte of it, then prints the kernel's lines about it:
 *   self <mapped MiB> <touched MiB>
 *   file mappings: <n>, <m> MiB copied from files */
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

int main(void) {
    char *a = mmap(NULL, 32 << 20, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (a == MAP_FAILED) {
        printf("FAIL: mmap of 32 MiB\n");
        return 1;
    }
    for (int i = 0; i < (1 << 20); i += 4096)
        a[i] = 1;
    int fd = open("/bin/linux-memuse", O_RDONLY);
    char *f = fd < 0 ? MAP_FAILED : mmap(NULL, 8192, PROT_READ, MAP_PRIVATE, fd, 0);
    if (f == MAP_FAILED || f[1] != 'E') {
        printf("FAIL: mapping /bin/linux-memuse\n");
        return 1;
    }
    static char text[16384];
    int m = open("/proc/sefar-mem", O_RDONLY);
    int n = m < 0 ? -1 : (int)read(m, text, sizeof text - 1);
    if (n <= 0) {
        printf("FAIL: reading /proc/sefar-mem\n");
        return 1;
    }
    text[n] = 0;
    char me[32];
    snprintf(me, sizeof me, "%d linux-memuse ", (int)getpid());
    for (char *line = strtok(text, "\n"); line; line = strtok(NULL, "\n")) {
        if (strncmp(line, me, strlen(me)) == 0)
            printf("self %s\n", line + strlen(me));
        else if (strncmp(line, "file mappings:", 14) == 0)
            printf("%s\n", line);
    }
    return 0;
}
