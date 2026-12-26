// Copyright 2026 NET SERVICE OGX. BSD-style license (see Chromium LICENSE).
#include "src/base/platform/platform.h"
#include "src/base/platform/platform-posix-time.h"

namespace v8::base {

TimezoneCache* OS::CreateTimezoneCache() {
  return new PosixDefaultTimezoneCache();
}

// The native toolchain produces a static executable with no loaded DSOs.
std::vector<OS::SharedLibraryAddress> OS::GetSharedLibraryAddresses() {
  return {};
}

// No external JIT profiler or platform-specific scheduler tuning.
void OS::SignalCodeMovingGC() {}
void OS::AdjustSchedulingParams() {}

// Sefar has no virtual address map query. Let the caller try its fallback.
std::optional<OS::MemoryRange> OS::GetFirstFreeMemoryRangeWithin(
    OS::Address, OS::Address, size_t, size_t) {
  return std::nullopt;
}

}  // namespace v8::base
