// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* A dynamically linked Linux program: the kernel loads it at a random
 * address (PIE) together with its interpreter, musl's dynamic loader
 * (/lib/ld-musl-x86_64.so.1), which then loads libgreet.so from /lib and
 * links everything. Then dlopen/dlsym load libplug.so at run time.
 * Prints "ok: <what>" per check and "linux-dyn: all ok" at the end. */
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int greet(const char *who, char *out, int n);
int greet_thread_count(void);
void greet_crash(void);
extern int greet_calls;

static int failures;
static void check(int ok, const char *what) {
    printf("%s: %s\n", ok ? "ok" : "FAIL", what);
    if (!ok) failures++;
}

static void *thread_main(void *arg) {
    char buf[32];
    greet("thread", buf, sizeof buf);
    return (void *)(long)greet_thread_count();
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    /* "linux-dyn crash": a fault in libgreet.so (the kernel's crash report). */
    if (argc > 1 && strcmp(argv[1], "crash") == 0)
        greet_crash();
    check((unsigned long)&main > 0x10000000UL, "loaded at a random (PIE) address");

    char buf[64];
    int n = greet("Sefar OS", buf, sizeof buf);
    check(n == 15 && strcmp(buf, "hello, Sefar OS") == 0, "call into libgreet.so");
    check(greet_calls == 1, "a variable of libgreet.so");

    pthread_t t;
    void *r;
    pthread_create(&t, NULL, thread_main, NULL);
    pthread_join(t, &r);
    check((long)r == 1 && greet_thread_count() == 1, "thread-local storage in libgreet.so");

    void *h = dlopen("libplug.so", RTLD_NOW);
    check(h != NULL, "dlopen libplug.so");
    if (h) {
        int (*sq)(int) = (int (*)(int))dlsym(h, "plug_square");
        const char *(*name)(void) = (const char *(*)(void))dlsym(h, "plug_name");
        check(sq && sq(12) == 144 && name && strcmp(name(), "plug") == 0, "dlsym and calls");
        check(dlsym(h, "missing") == NULL && dlerror() != NULL, "dlsym of a missing symbol");
        dlclose(h);
    }
    check(dlopen("libnone.so", RTLD_NOW) == NULL, "dlopen of a missing library fails");

    char *p = malloc(1 << 20);
    check(p != NULL, "malloc from the shared libc");
    free(p);

    printf(failures ? "linux-dyn: %d failed\n" : "linux-dyn: all ok\n", failures);
    return failures;
}
