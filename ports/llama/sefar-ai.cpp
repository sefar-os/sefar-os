// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Run a language model inside Sefar OS, on the processor, with no network
// (docs/sefar-ai-model-plan.md, stage 2). The engine is llama.cpp (MIT).
//
//     sefar-ai run   MODEL.gguf [options] TEXT...
//     sefar-ai speed MODEL.gguf [options] TEXT...
//
//     -n TOKENS   most tokens to write (128)     -s SECONDS  most time to write (none)
//     -t THREADS  (all)                          -o FILE     add the answer and the times to FILE
//     -raw        the text as it is, without the model's chat form
//     -hide       the answer only in FILE
//
// `speed` asks twice, with half the threads and with all of them: on many
// processors two threads share a core, and all of them are not always faster.
// The most likely word is always taken, so the same request gives the same
// answer.

#include "llama.h"

#include <algorithm>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <thread>
#include <vector>

static int usage() {
    fprintf(stderr, "usage: sefar-ai run|speed MODEL.gguf [-n TOKENS] [-s SECONDS] [-t THREADS] "
                    "[-o FILE] [-raw] [-hide] TEXT...\n");
    return 2;
}

static FILE * copy;   // -o
static bool hidden;   // -hide

// One line of figures, on the screen and in the file.
static void tell(const char * form, ...) __attribute__((format(printf, 1, 2)));
static void tell(const char * form, ...) {
    char line[256];
    va_list args;
    va_start(args, form);
    vsnprintf(line, sizeof line, form, args);
    va_end(args);
    fprintf(stderr, "[sefar-ai] %s\n", line);
    if (copy) {
        fprintf(copy, "%s\n", line);
        fflush(copy);
    }
}

static void set_tokens(llama_batch_ext * batch, const llama_token * tokens, int n, int at) {
    llama_batch_ext_clear(batch);
    for (int i = 0; i < n; i++) {
        const int32_t idx = llama_batch_ext_add_token(batch, 0, tokens[i]);
        const llama_pos pos = at + i;
        llama_batch_ext_set_pos(batch, idx, &pos);
    }
    llama_batch_ext_set_output_logits(batch, n - 1, true);
}

// Answer `tokens`; `show` writes the words as they come.
static bool answer(llama_model * model, const std::vector<llama_token> & tokens, int threads, int most,
                   double seconds, bool show) {
    const llama_vocab * vocab = llama_model_get_vocab(model);
    const int n = tokens.size();
    llama_context_params cp = llama_context_default_params();
    cp.n_ctx = n + most;
    cp.n_batch = n;
    cp.n_threads = cp.n_threads_batch = threads;
    llama_context * ctx = llama_init_from_model(model, cp);
    if (!ctx) {
        tell("not enough memory to answer");
        return false;
    }
    llama_sampler * pick = llama_sampler_init_greedy();
    llama_batch_ext * batch = llama_batch_ext_init(ctx);

    const int64_t t1 = ggml_time_us();
    int64_t t2 = t1;
    set_tokens(batch, tokens.data(), n, 0);
    int made = 0;
    bool right = true;
    for (int at = 0; made < most; made++) {
        if (llama_process(ctx, LLAMA_PROCESS_TYPE_DECODE, batch)) {
            tell("the model stopped");
            right = false;
            break;
        }
        at += made ? 1 : n;
        llama_token next = llama_sampler_sample(pick, ctx, -1);
        if (!made) t2 = ggml_time_us();
        if (llama_vocab_is_eog(vocab, next)) break;
        char piece[256];
        const int k = llama_token_to_piece(vocab, next, piece, sizeof piece, 0, false);
        if (k > 0 && show) {
            if (!hidden) {
                fwrite(piece, 1, k, stdout);
                fflush(stdout);
            }
            if (copy) fwrite(piece, 1, k, copy);
        }
        if (seconds > 0 && ggml_time_us() - t2 > seconds * 1e6) {
            made++;
            break;
        }
        set_tokens(batch, &next, 1, at);
    }
    const int64_t t3 = ggml_time_us();
    if (show) {
        if (!hidden) printf("\n");
        fflush(stdout);
        if (copy) fprintf(copy, "\n");
    }
    // The first word comes with the reading; the others are the writing.
    tell("%d threads: %d tokens read in %.1f s (%.1f a second), %d written, %.2f a second", threads, n,
         (t2 - t1) / 1e6, n * 1e6 / std::max<int64_t>(t2 - t1, 1), made,
         made > 1 ? (made - 1) * 1e6 / std::max<int64_t>(t3 - t2, 1) : 0.0);

    llama_batch_ext_free(batch);
    llama_sampler_free(pick);
    llama_free(ctx);
    return right;
}

int main(int argc, char ** argv) {
    if (argc < 4) return usage();
    const bool speed = !strcmp(argv[1], "speed");
    if (!speed && strcmp(argv[1], "run")) return usage();
    const char * path = argv[2];
    int most = 128, threads = 0;
    double seconds = 0;
    bool raw = false;
    std::string text;
    for (int i = 3; i < argc; i++) {
        const bool more = i + 1 < argc;
        if (!strcmp(argv[i], "-n") && more) most = atoi(argv[++i]);
        else if (!strcmp(argv[i], "-t") && more) threads = atoi(argv[++i]);
        else if (!strcmp(argv[i], "-s") && more) seconds = atof(argv[++i]);
        else if (!strcmp(argv[i], "-o") && more) {
            if (!(copy = fopen(argv[++i], "a"))) perror(argv[i]);
        }
        else if (!strcmp(argv[i], "-raw")) raw = true;
        else if (!strcmp(argv[i], "-hide")) hidden = true;
        else text += (text.empty() ? "" : " ") + std::string(argv[i]);
    }
    if (text.empty() || most < 1) return usage();
    if (threads < 1) threads = std::max(1u, std::thread::hardware_concurrency());

    // Only what goes wrong is told.
    llama_log_set([](ggml_log_level level, const char * line, void *) {
        if (level == GGML_LOG_LEVEL_ERROR) fputs(line, stderr);
    }, nullptr);
    llama_backend_init();

    const int64_t t0 = ggml_time_us();
    llama_model_params mp = llama_model_default_params();
    mp.load_mode = LLAMA_LOAD_MODE_NONE; // read into memory: a mapping would hold a copy
    llama_model * model = llama_model_load_from_file(path, mp);
    if (!model) {
        tell("%s cannot be loaded", path);
        return 1;
    }
    const double took = (ggml_time_us() - t0) / 1e6;
    tell("loaded in %.1f s (%.0f MB, %.0f MB a second)", took, llama_model_size(model) / 1e6,
         llama_model_size(model) / 1e6 / took);

    if (const char * form = raw ? nullptr : llama_model_chat_template(model, nullptr)) {
        const llama_chat_message said = { "user", text.c_str() };
        std::vector<char> out(text.size() * 2 + 1024);
        const int n = llama_chat_apply_template(form, &said, 1, true, out.data(), out.size());
        if (n > 0 && (size_t) n <= out.size()) text.assign(out.data(), n);
    }
    std::vector<llama_token> tokens(text.size() + 8);
    const int n = llama_tokenize(llama_model_get_vocab(model), text.c_str(), text.size(), tokens.data(),
                                 tokens.size(), true, true);
    if (n < 1) {
        tell("the text cannot be read");
        return 1;
    }
    tokens.resize(n);

    bool right = true;
    if (speed && threads > 1) right = answer(model, tokens, threads / 2, most, seconds, true);
    right = right && answer(model, tokens, threads, most, seconds, !speed || threads < 2);
    llama_model_free(model);
    if (copy) fclose(copy);
    return !right;
}
