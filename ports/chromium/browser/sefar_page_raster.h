// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Sefar GPU v2. Fill only constant 32-bit spans already clipped by Skia.
// A failed tile returns false so the caller repaints the ENTIRE rectangle.
#ifndef SEFAR_PAGE_RASTER_H_
#define SEFAR_PAGE_RASTER_H_
#include <stddef.h>
#include <stdint.h>

namespace sefar_page {
template<class Submit>
inline bool Try(void* dst, uint32_t color, int w, size_t stride, int h,
                Submit submit) {
  if (!dst || (color >> 24) != 255 || w < 64 || h < 32 ||
      w > 8192 || h > 8192 || int64_t{w} * h < 16384 ||
      stride < static_cast<size_t>(w)*4 || stride > 65536 ||
      ((reinterpret_cast<uintptr_t>(dst) | stride) & 3)) return false;
  for (int y=0; y<h; y+=256) {
    for (int x=0; x<w; x+=256) {
      const unsigned width = w-x > 256 ? 256 : w-x;
      const unsigned height = h-y > 256 ? 256 : h-y;
      auto* p = static_cast<uint8_t*>(dst) + size_t(y)*stride + x*4;
      const uint64_t layout = (uint64_t(stride)<<32) | (height<<16) | width;
      if (!submit(p, layout, color)) return false;
    }
  }
  return true;
}

#if defined(SEFAR_PAGE_RASTER)
inline bool Fill(void* dst, uint32_t color, int w, size_t stride, int h) {
  return Try(dst,color,w,stride,h,[](void* p, uint64_t layout, uint32_t argb) {
    // Native Sefar syscall, not libc's Linux compatibility numbering.
    register uint64_t a asm("r10") = layout;
    register uint64_t b asm("r8") = argb;
    long result = 86; // GPU(version=2, PAGE_FILL=10, output, layout, color)
    asm volatile("syscall" : "+a"(result) :
                 "D"(2UL), "S"(10UL), "d"(p), "r"(a), "r"(b)
                 : "rcx", "r11", "memory", "cc");
    return result == 0;
  });
}
#endif
}  // namespace sefar_page
#endif
