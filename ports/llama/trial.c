// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// How fast language models run on this computer (docs/sefar-ai-model-plan.md):
// started by itself from a USB drive made with scripts/make-model-stick.py.
// Both models of the drive answer, the figures go on the screen and in
// RESULT-n.txt on the part of the drive that a Mac or Windows can read.
// Nothing is installed. It never ends, so that its last lines stay.
#include <cpuid.h>
#include <errno.h>
#include <fcntl.h>
#include <spawn.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static char result[40];

static void tell(const char *form, ...) {
    char line[300];
    va_list args;
    va_start(args, form);
    vsnprintf(line, sizeof line, form, args);
    va_end(args);
    printf("[trial] %s\n", line);
    fflush(stdout);
    FILE *f = result[0] ? fopen(result, "a") : 0;
    if (f) {
        fprintf(f, "%s\n", line);
        fclose(f);
    }
}

// The value of the first line of /proc/`file` that starts with `name`.
static void proc(const char *file, const char *name, char *out, int size) {
    char line[200];
    snprintf(out, size, "?");
    FILE *f = fopen(file, "r");
    if (!f) return;
    while (fgets(line, sizeof line, f)) {
        char *v = strchr(line, ':');
        if (!v || strncmp(line, name, strlen(name))) continue;
        for (v++; *v == ' '; v++) {}
        v[strcspn(v, "\n")] = 0;
        snprintf(out, size, "%s", v);
        break;
    }
    fclose(f);
}

// 2: AVX2, FMA, BMI and F16C; 1: AVX and F16C; 0: neither. The system must
// have turned AVX on.
static int kind(void) {
    unsigned a, b, c, d, b7 = 0;
    if (!__get_cpuid(1, &a, &b, &c, &d)) return 0;
    if (!(c & bit_OSXSAVE) || !(c & bit_AVX) || !(c & bit_F16C)) return 0;
    unsigned lo, hi;
    __asm__("xgetbv" : "=a"(lo), "=d"(hi) : "c"(0));
    if ((lo & 6) != 6) return 0;
    if (__get_cpuid_count(7, 0, &a, &b7, &c, &d) && (b7 & bit_AVX2) && (b7 & bit_BMI) && (b7 & bit_BMI2)) {
        __get_cpuid(1, &a, &b, &c, &d);
        if (c & bit_FMA) return 2;
    }
    return 1;
}

static int ask(const char *engine, const char *name, const char *file, int raw, const char *text) {
    if (access(file, R_OK)) {
        tell("%s: %s is not on this drive", name, file);
        return 1;
    }
    tell("--- %s ---", name);
    char *argv[20] = {"sefar-ai", "speed", (char *)file, "-n", "64", "-s", "40"};
    int n = 7;
    if (result[0]) { argv[n++] = "-o"; argv[n++] = result; }
    if (raw) argv[n++] = "-raw";
    argv[n++] = (char *)text;
    pid_t pid;
    int status = -1, e = posix_spawn(&pid, engine, 0, 0, argv, 0);
    if (e || waitpid(pid, &status, 0) != pid) {
        tell("not started: %s", strerror(e ? e : errno));
        return 1;
    }
    if (WIFSIGNALED(status)) tell("ended by signal %d", WTERMSIG(status));
    else if (WEXITSTATUS(status)) tell("ended with %d", WEXITSTATUS(status));
    return status != 0;
}

int main(void) {
    char cpu[100], memory[60], room[60];
    for (int i = 1; i < 100 && !result[0]; i++) {
        char name[40];
        snprintf(name, sizeof name, "/disk/RESULT-%d.txt", i);
        if (access(name, F_OK) == 0) continue; // kernels before 0.68.0 ignore O_EXCL
        int fd = open(name, O_WRONLY | O_CREAT, 0644);
        if (fd < 0) break;
        close(fd);
        strcpy(result, name);
    }
    proc("/proc/cpuinfo", "model name", cpu, sizeof cpu);
    proc("/proc/meminfo", "MemTotal", memory, sizeof memory);
    proc("/proc/meminfo", "MemFree", room, sizeof room);
    int k = kind();
    tell("Sefar OS: how fast language models run here, on the processor, no network");
    tell("processor: %s, %ld threads, %s", cpu, sysconf(_SC_NPROCESSORS_ONLN),
         k == 2 ? "AVX2" : k ? "AVX" : "no AVX");
    tell("memory: %s, free %s", memory, room);
    if (!result[0]) tell("the figures cannot be written on the drive: photograph the screen");

    int failed = 0;
    if (!k) {
        tell("the engine needs a processor with AVX");
        failed = 1;
    } else {
        const char *engine = k == 2 ? "/data/llm/sefar-ai-avx2" : "/data/llm/sefar-ai-avx";
        failed += ask(engine, "small model, qwen 0.5B", "/data/llm/small.gguf", 0,
                      "Write three sentences about the sea.");
        // The beginning of the answer is given, so that it answers at once.
        failed += ask(engine, "large model, qwen3 4B: loading takes minutes", "/data/llm/large.gguf", 1,
                      "<|im_start|>user\nWhat is an operating system, and what does it do for the programs and "
                      "for the person who uses the computer? Answer in two short sentences.<|im_end|>\n"
                      "<|im_start|>assistant\n<think>\n\n</think>\n\nAn operating system is");
    }
    tell("%s", failed ? "FINISHED, not everything worked" : "FINISHED, everything worked");
    printf("\n[trial] Photograph this screen. Then switch the computer off and take the drive out.\n");
    if (result[0]) printf("[trial] The same figures are on the drive: SEFAR, %s\n", result + 6);
    fflush(stdout);
    for (;;) sleep(3600);
}
