// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// C++ on Sefar (C1.4): libc++, libc++abi and libunwind on relibc.
// Strings, containers, std::thread with a mutex, an exception thrown
// and caught (stack unwinding), a destructor run during unwinding.
#include <algorithm>
#include <cstdio>
#include <map>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

static int fails;
static void check(bool ok, const char* what) {
    std::printf("[cxx-basic] %s: %s\n", ok ? "ok" : "FAILED", what);
    if (!ok) fails++;
}

static int destroyed;
struct Guard { ~Guard() { destroyed++; } };

static int deep(int n) {
    Guard g;
    if (n == 0) throw std::runtime_error("from deep");
    return deep(n - 1) + 1;
}

int main() {
    std::string s = "Sefar";
    s += " OS";
    check(s == "Sefar OS" && s.size() == 8, "std::string");

    std::vector<int> v{5, 3, 9, 1};
    std::sort(v.begin(), v.end());
    std::map<std::string, int> m{{"a", 1}, {"b", 2}};
    check(v.front() == 1 && v.back() == 9 && m["b"] == 2, "vector, sort, map");

    auto p = std::make_unique<std::string>("heap");
    check(*p == "heap", "unique_ptr");

    std::mutex mu;
    long total = 0;
    std::vector<std::thread> ts;
    for (int i = 0; i < 4; i++)
        ts.emplace_back([&] {
            for (int k = 0; k < 10000; k++) { std::lock_guard<std::mutex> l(mu); total++; }
        });
    for (auto& t : ts) t.join();
    check(total == 40000, "std::thread and std::mutex");

    bool caught = false;
    try {
        deep(5);
    } catch (const std::runtime_error& e) {
        caught = std::string(e.what()) == "from deep";
    }
    check(caught, "exception thrown and caught");
    check(destroyed == 6, "destructors ran while unwinding");

    std::printf("[cxx-basic] %d failed\n", fails);
    return fails;
}
