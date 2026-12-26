// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* Processes, signals and threads as Linux programs use them: fork with
 * copy-on-write memory, execve, waitpid, pipes between processes, signal
 * handlers, kill, pthreads (clone + futex), poll and the working directory.
 * Prints "ok: <what>" per check and "linux-proc: all ok" at the end; the
 * kernel tests check those lines. With argv[1] == "exec-child" it is the
 * program started by the execve check. */
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

static int failures;
static void check(int ok, const char *what) {
    printf("%s: %s\n", ok ? "ok" : "FAIL", what);
    if (!ok) failures++;
}

static volatile sig_atomic_t got_usr1;
static void on_usr1(int s) { got_usr1 = s; }

static int counter;
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static void *worker(void *arg) {
    for (int i = 0; i < 1000; i++) {
        pthread_mutex_lock(&lock);
        counter++;
        pthread_mutex_unlock(&lock);
    }
    return arg;
}

static int shared = 1;

int main(int argc, char **argv, char **envp) {
    if (argc > 1 && strcmp(argv[1], "exec-child") == 0) {
        const char *v = getenv("SEFAR_TEST");
        return v && strcmp(v, "yes") == 0 ? 42 : 3;
    }
    setvbuf(stdout, NULL, _IONBF, 0);

    /* fork: exit status, and the child's writes stay in the child. */
    pid_t pid = fork();
    if (pid == 0) {
        shared = 99;
        _exit(7);
    }
    int st = 0;
    check(pid > 0 && waitpid(pid, &st, 0) == pid && WIFEXITED(st) && WEXITSTATUS(st) == 7,
          "fork + waitpid exit status 7");
    check(shared == 1, "copy-on-write: the child's change is not seen");

    /* A pipe between parent and child. */
    int fds[2];
    pipe(fds);
    pid = fork();
    if (pid == 0) {
        close(fds[0]);
        write(fds[1], "ping", 4);
        _exit(0);
    }
    close(fds[1]);
    char buf[8] = {0};
    ssize_t n = read(fds[0], buf, sizeof buf);
    waitpid(pid, &st, 0);
    check(n == 4 && memcmp(buf, "ping", 4) == 0, "pipe from child to parent");
    close(fds[0]);

    /* execve with arguments and an environment. */
    pid = fork();
    if (pid == 0) {
        char *args[] = {"/bin/linux-proc", "exec-child", NULL};
        char *env[] = {"SEFAR_TEST=yes", NULL};
        execve("/bin/linux-proc", args, env);
        _exit(1);
    }
    waitpid(pid, &st, 0);
    check(WIFEXITED(st) && WEXITSTATUS(st) == 42, "execve with argv and envp");

    /* execve of something missing fails and the program goes on. */
    char *none[] = {"nope", NULL};
    check(execve("/bin/does-not-exist", none, envp) == -1 && errno == ENOENT,
          "execve of a missing file returns ENOENT");

    /* A signal handler runs, and the program continues after it. */
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = on_usr1;
    sigaction(SIGUSR1, &sa, NULL);
    kill(getpid(), SIGUSR1);
    check(got_usr1 == SIGUSR1, "signal handler for SIGUSR1");

    /* A blocked signal waits until it is unblocked. */
    sigset_t set;
    sigemptyset(&set);
    sigaddset(&set, SIGUSR1);
    got_usr1 = 0;
    sigprocmask(SIG_BLOCK, &set, NULL);
    kill(getpid(), SIGUSR1);
    int early = got_usr1;
    sigprocmask(SIG_UNBLOCK, &set, NULL);
    check(early == 0 && got_usr1 == SIGUSR1, "blocked signal delivered when unblocked");

    /* SIGTERM ends a child that waits in pause(). */
    pid = fork();
    if (pid == 0) {
        for (;;) pause();
    }
    usleep(20000);
    kill(pid, SIGTERM);
    waitpid(pid, &st, 0);
    check(WIFSIGNALED(st) && WTERMSIG(st) == SIGTERM, "kill: child ended by SIGTERM");

    /* WNOHANG returns 0 while the child runs. */
    pid = fork();
    if (pid == 0) {
        usleep(50000);
        _exit(0);
    }
    int r = waitpid(pid, &st, WNOHANG);
    waitpid(pid, &st, 0);
    check(r == 0, "waitpid WNOHANG while the child runs");

    /* Threads: pthread_create/join and a mutex (clone, futex). */
    pthread_t t[4];
    for (int i = 0; i < 4; i++) pthread_create(&t[i], NULL, worker, NULL);
    for (int i = 0; i < 4; i++) pthread_join(t[i], NULL);
    check(counter == 4000, "4 threads with a mutex count to 4000");

    /* poll: nothing to read, then something. */
    pipe(fds);
    struct pollfd pf = {.fd = fds[0], .events = POLLIN};
    int before = poll(&pf, 1, 0);
    write(fds[1], "x", 1);
    int after = poll(&pf, 1, 100);
    check(before == 0 && after == 1 && (pf.revents & POLLIN), "poll on a pipe");

    /* Working directory and relative paths. */
    char cwd[64];
    check(chdir("/tmp") == 0 && getcwd(cwd, sizeof cwd) && strcmp(cwd, "/tmp") == 0,
          "chdir and getcwd");
    FILE *f = fopen("rel.txt", "w");
    if (f) {
        fputs("relative\n", f);
        fclose(f);
    }
    struct stat sb;
    check(stat("/tmp/rel.txt", &sb) == 0 && sb.st_size == 9, "relative path from the working directory");

    printf(failures ? "linux-proc: %d failed\n" : "linux-proc: all ok\n", failures);
    return failures;
}
