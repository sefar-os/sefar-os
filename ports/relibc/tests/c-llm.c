// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Ask the language model on the disk the same questions with both builds of
// the engine (scripts/build-llama.py, docs/sefar-ai-model-plan.md): the
// answers are compared with the ones the same model gives on the Mac.
// Skipped without /data/model.gguf, /data/sefar-ai-avx and -avx2.
#include <spawn.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>


static int ask(const char *program, const char *question) {
    printf("[c-llm] %s: %s\n", program, question);
    fflush(stdout);
    char *argv[] = {"sefar-ai", "run", "/data/model.gguf", "-n", "24", (char *)question, 0};
    pid_t pid;
    int status = -1, e = posix_spawn(&pid, program, 0, 0, argv, 0);
    if (e || waitpid(pid, &status, 0) != pid) {
        printf("[c-llm] not started: %s\n", strerror(e));
        return 1;
    }
    printf("[c-llm] ended %s %d\n", WIFSIGNALED(status) ? "by signal" : "with",
           WIFSIGNALED(status) ? WTERMSIG(status) : WEXITSTATUS(status));
    return status != 0;
}

int main(void) {
    if (access("/data/model.gguf", R_OK)) {
        printf("[c-llm] skipped: no /data/model.gguf\n");
        return 0;
    }
    int failed = ask("/data/sefar-ai-avx", "What is the capital of Algeria?")
        + ask("/data/sefar-ai-avx2", "What is the capital of Algeria?")
        + ask("/data/sefar-ai-avx2", "Write one sentence about the sea.");
    printf("[c-llm] %d failed\n", failed);
    return failed != 0;
}
