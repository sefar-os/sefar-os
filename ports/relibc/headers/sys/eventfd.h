#pragma once
#include <errno.h>
#include <stdint.h>
#include <sys/syscall.h>
#include <unistd.h>

typedef uint64_t eventfd_t;
#define EFD_SEMAPHORE 1
#define EFD_NONBLOCK 04000
#define EFD_CLOEXEC 02000000

static inline int eventfd(unsigned int initial, int flags) {
    long result = syscall(__NR_eventfd2, (long)initial, (long)flags, 0L, 0L, 0L, 0L);
    if (result < 0) {
        errno = (int)-result;
        return -1;
    }
    return (int)result;
}
