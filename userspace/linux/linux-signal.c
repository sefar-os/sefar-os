// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

/* Signals as Linux programs rely on them: faults delivered to a handler
 * with siginfo and a ucontext_t the handler may change (JavaScript engines
 * resume after a fault this way), all registers back after the handler,
 * per-thread masks and thread-directed signals, sigaltstack (Rust's and
 * Firefox's stack overflow handlers) and the default action of a fault.
 * Prints "ok: <what>" per check and "linux-signal: all ok" at the end; the
 * kernel tests check those lines. */
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <signal.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <ucontext.h>
#include <unistd.h>

static int failures;
static void check(int ok, const char *what) {
    printf("%s: %s\n", ok ? "ok" : "FAIL", what);
    if (!ok) failures++;
}

static long tid(void) { return syscall(SYS_gettid); }

/* Labels inside the asm below, where the handlers resume. */
extern char segv_insn[], segv_resume[], ill_insn[], ill_resume[], fpe_insn[], fpe_resume[];

/* ---- SIGSEGV: siginfo, ucontext, change RIP and RAX, registers kept ---- */

static volatile long segv_tid;
static volatile int segv_code, segv_trapno, segv_layout;
static volatile uintptr_t segv_addr, segv_rip;

static void on_segv(int s, siginfo_t *si, void *ctx) {
    ucontext_t *uc = ctx;
    segv_tid = tid();
    segv_code = si->si_code;
    segv_addr = (uintptr_t)si->si_addr;
    segv_rip = uc->uc_mcontext.gregs[REG_RIP];
    segv_trapno = uc->uc_mcontext.gregs[REG_TRAPNO];
    /* Linux's rt_sigframe: siginfo right after the 304-byte ucontext. */
    segv_layout = s == SIGSEGV && (char *)si - (char *)uc == 304 && uc->uc_mcontext.fpregs != NULL;
    /* Clobber what the interrupted code still needs: a system call
     * overwrites RCX and R11, and XMM0 is changed here. */
    getpid();
    __asm__ volatile("pxor %%xmm0, %%xmm0" ::: "xmm0");
    uc->uc_mcontext.gregs[REG_RIP] = (greg_t)segv_resume;
    uc->uc_mcontext.gregs[REG_RAX] = 0x4444;
}

/* Fault on a read of address 0x10 with known values in RCX, R11, XMM0;
 * returns what those registers (and RAX) hold after the handler. */
__attribute__((noinline)) static void segv_with_registers(uint64_t out[4]) {
    __asm__ volatile(
        "movq $0x1111, %%rcx\n"
        "movq $0x2222, %%r11\n"
        "movq $0x3333, %%rax\n"
        "movq %%rax, %%xmm0\n"
        ".globl segv_insn\n"
        "segv_insn:\n"
        "movq 0x10, %%rax\n"
        ".globl segv_resume\n"
        "segv_resume:\n"
        "movq %%rcx, 0(%0)\n"
        "movq %%r11, 8(%0)\n"
        "movq %%xmm0, 16(%0)\n"
        "movq %%rax, 24(%0)\n"
        :
        : "r"(out)
        : "rax", "rcx", "r11", "xmm0", "memory");
}

/* ---- SIGILL and SIGFPE ---- */

static volatile int ill_code, fpe_code;
static volatile uintptr_t ill_addr, fpe_addr;

static void on_ill(int s, siginfo_t *si, void *ctx) {
    (void)s;
    ill_code = si->si_code;
    ill_addr = (uintptr_t)si->si_addr;
    ((ucontext_t *)ctx)->uc_mcontext.gregs[REG_RIP] = (greg_t)ill_resume;
}

static void on_fpe(int s, siginfo_t *si, void *ctx) {
    (void)s;
    fpe_code = si->si_code;
    fpe_addr = (uintptr_t)si->si_addr;
    ((ucontext_t *)ctx)->uc_mcontext.gregs[REG_RIP] = (greg_t)fpe_resume;
}

__attribute__((noinline)) static void ill_and_fpe(void) {
    __asm__ volatile(
        ".globl ill_insn\n"
        "ill_insn:\n"
        "ud2\n"
        ".globl ill_resume\n"
        "ill_resume:\n"
        "xorl %%edx, %%edx\n"
        "movl $1, %%eax\n"
        "xorl %%ecx, %%ecx\n"
        ".globl fpe_insn\n"
        "fpe_insn:\n"
        "divl %%ecx\n"
        ".globl fpe_resume\n"
        "fpe_resume:\n"
        :
        :
        : "rax", "rcx", "rdx", "memory");
}

/* ---- a fault in another thread is handled there ---- */

static void *segv_thread(void *arg) {
    uint64_t out[4];
    *(long *)arg = tid();
    segv_with_registers(out);
    return NULL;
}

/* ---- per-thread masks and thread-directed signals ---- */

static volatile long usr1_tid, usr2_tid;
static volatile int usr1_code, usr1_pid;
static void on_usr1(int s, siginfo_t *si, void *ctx) {
    (void)s, (void)ctx;
    usr1_code = si->si_code;
    usr1_pid = si->si_pid;
    usr1_tid = tid();
}
static void on_usr2(int s) {
    (void)s;
    usr2_tid = tid();
}

static volatile int stop_worker;
static volatile long worker_tid;
static void *worker(void *arg) {
    (void)arg;
    worker_tid = tid();
    while (!stop_worker) usleep(1000); /* system calls: delivery points */
    return NULL;
}

/* ---- sigaltstack ---- */

static char *alt_base;
static volatile int alt_on, alt_flags_onstack, alt_uc_ok;
static void on_alt(int s, siginfo_t *si, void *ctx) {
    (void)s, (void)si;
    char here;
    stack_t cur;
    alt_on = &here >= alt_base && &here < alt_base + 65536;
    alt_flags_onstack = sigaltstack(NULL, &cur) == 0 && (cur.ss_flags & SS_ONSTACK);
    ucontext_t *uc = ctx;
    alt_uc_ok = uc->uc_stack.ss_sp == alt_base && uc->uc_stack.ss_size == 65536;
}

static void on_overflow(int s, siginfo_t *si, void *ctx) {
    (void)si, (void)ctx;
    char here;
    _exit(s == SIGSEGV && &here >= alt_base && &here < alt_base + 65536 ? 42 : 1);
}

static volatile int depth_limit = 1 << 30; /* never reached: 8 MiB first */
__attribute__((noinline)) static int recurse(int n) {
    volatile char buf[1024];
    buf[0] = (char)n;
    if (n >= depth_limit) return buf[0];
    return recurse(n + 1) + buf[0];
}

static void handle(int sig, void (*fn)(int, siginfo_t *, void *), int extra) {
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_sigaction = fn;
    sa.sa_flags = SA_SIGINFO | extra;
    sigaction(sig, &sa, NULL);
}

static int wait_for(volatile long *v) {
    for (int i = 0; i < 2000 && *v == 0; i++) usleep(1000);
    return *v != 0;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);

    check(offsetof(ucontext_t, uc_mcontext) == 40 && offsetof(ucontext_t, uc_sigmask) == 296,
          "ucontext_t layout is Linux's");

    /* A page fault reaches the handler, which resumes elsewhere. */
    handle(SIGSEGV, on_segv, 0);
    uint64_t out[4] = {0};
    segv_with_registers(out);
    check(segv_layout, "SIGSEGV handler gets Linux's rt_sigframe (siginfo after ucontext)");
    check(segv_code == SEGV_MAPERR && segv_addr == 0x10, "SIGSEGV si_code SEGV_MAPERR, si_addr");
    check(segv_rip == (uintptr_t)segv_insn && segv_trapno == 14, "ucontext RIP and trap number of the fault");
    check(out[3] == 0x4444, "the handler's change to RAX is kept");
    check(out[0] == 0x1111 && out[1] == 0x2222, "RCX and R11 restored after the handler");
    check(out[2] == 0x3333, "XMM0 restored after the handler");
    check(segv_tid == tid(), "the fault is handled on the faulting thread");

    /* The same in a second thread: its own handler run, on that thread. */
    segv_tid = 0;
    long t2 = 0;
    pthread_t th;
    pthread_create(&th, NULL, segv_thread, &t2);
    pthread_join(th, NULL);
    check(t2 != 0 && segv_tid == t2, "a fault in a second thread is handled on that thread");

    /* Invalid opcode and integer divide by zero. */
    handle(SIGILL, on_ill, 0);
    handle(SIGFPE, on_fpe, 0);
    ill_and_fpe();
    check(ill_code == ILL_ILLOPN && ill_addr == (uintptr_t)ill_insn, "ud2: SIGILL, ILL_ILLOPN at its address");
    check(fpe_code == FPE_INTDIV && fpe_addr == (uintptr_t)fpe_insn, "divide by zero: SIGFPE, FPE_INTDIV");

    /* Default action: the process ends with SIGSEGV. */
    pid_t pid = fork();
    if (pid == 0) {
        signal(SIGSEGV, SIG_DFL);
        *(volatile int *)0 = 1;
        _exit(0);
    }
    int st = 0;
    check(waitpid(pid, &st, 0) == pid && WIFSIGNALED(st) && WTERMSIG(st) == SIGSEGV,
          "an unhandled fault ends the process with SIGSEGV");

    /* A blocked SIGSEGV cannot be held back: the process ends. */
    pid = fork();
    if (pid == 0) {
        handle(SIGSEGV, on_segv, 0);
        sigset_t s;
        sigemptyset(&s);
        sigaddset(&s, SIGSEGV);
        sigprocmask(SIG_BLOCK, &s, NULL);
        *(volatile int *)0 = 1;
        _exit(0);
    }
    st = 0;
    check(waitpid(pid, &st, 0) == pid && WIFSIGNALED(st) && WTERMSIG(st) == SIGSEGV,
          "a fault with SIGSEGV blocked ends the process");

    /* A fault with a stack pointer near 0: no room for the frame, so the
     * process ends (and the kernel does not). */
    pid = fork();
    if (pid == 0) {
        handle(SIGSEGV, on_segv, 0);
        __asm__ volatile("movq $8, %%rsp\n movq 0x10, %%rax" ::: "rax", "memory");
        _exit(0);
    }
    st = 0;
    check(waitpid(pid, &st, 0) == pid && WIFSIGNALED(st) && WTERMSIG(st) == SIGSEGV,
          "a fault with an unusable stack ends the process");

    /* kill(): siginfo says who sent it. */
    handle(SIGUSR1, on_usr1, 0);
    kill(getpid(), SIGUSR1);
    check(usr1_tid == tid() && usr1_code == SI_USER && usr1_pid == getpid(), "kill: si_code SI_USER and si_pid");

    /* Per-thread masks: with SIGUSR1 blocked here, a signal for the process
     * goes to the thread that does not block it. */
    pthread_t w;
    pthread_create(&w, NULL, worker, NULL);
    wait_for(&worker_tid);
    sigset_t usr1;
    sigemptyset(&usr1);
    sigaddset(&usr1, SIGUSR1);
    pthread_sigmask(SIG_BLOCK, &usr1, NULL);
    usr1_tid = 0;
    kill(getpid(), SIGUSR1);
    check(wait_for(&usr1_tid) && usr1_tid == worker_tid, "a process signal goes to a thread that does not block it");
    pthread_sigmask(SIG_UNBLOCK, &usr1, NULL);

    /* pthread_kill (tgkill): only that thread runs the handler. */
    signal(SIGUSR2, on_usr2);
    pthread_kill(w, SIGUSR2);
    check(wait_for(&usr2_tid) && usr2_tid == worker_tid, "pthread_kill runs the handler on that thread");
    stop_worker = 1;
    pthread_join(w, NULL);

    /* sigsuspend: waits with a temporary mask, the old one comes back. */
    pthread_sigmask(SIG_BLOCK, &usr1, NULL);
    usr1_tid = 0;
    raise(SIGUSR1);
    sigset_t none;
    sigemptyset(&none);
    int r = sigsuspend(&none);
    sigset_t now;
    pthread_sigmask(SIG_BLOCK, NULL, &now);
    check(r == -1 && errno == EINTR && usr1_tid == tid() && sigismember(&now, SIGUSR1),
          "sigsuspend runs the handler and restores the mask");
    pthread_sigmask(SIG_UNBLOCK, &usr1, NULL);

    /* sigaltstack: a handler with SA_ONSTACK runs on it. */
    alt_base = malloc(65536);
    stack_t ss = {.ss_sp = alt_base, .ss_size = 65536, .ss_flags = 0};
    stack_t old;
    check(sigaltstack(&ss, NULL) == 0 && sigaltstack(NULL, &old) == 0 && old.ss_sp == alt_base &&
              old.ss_size == 65536 && old.ss_flags == 0,
          "sigaltstack set and read back");
    handle(SIGUSR2, on_alt, SA_ONSTACK);
    raise(SIGUSR2);
    check(alt_on && alt_flags_onstack && alt_uc_ok, "SA_ONSTACK handler runs on the alternate stack (SS_ONSTACK)");

    /* Stack overflow: caught on the alternate stack (as Rust programs and
     * Firefox report it). */
    pid = fork();
    if (pid == 0) {
        handle(SIGSEGV, on_overflow, SA_ONSTACK);
        recurse(0);
        _exit(2);
    }
    st = 0;
    check(waitpid(pid, &st, 0) == pid && WIFEXITED(st) && WEXITSTATUS(st) == 42,
          "a stack overflow is caught on the alternate stack");

    if (failures == 0) printf("linux-signal: all ok\n");
    return failures != 0;
}
