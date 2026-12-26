// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Validate Skia's tile splitting with a pitched destination and an interior
// clip. No guest system calls are used on the host.
#include "../browser/sefar_page_raster.h"
#include <cassert>
#include <vector>

int main() {
  constexpr unsigned pitch = 560, height = 326;
  constexpr uint32_t fill = 0xffe57930;
  std::vector<uint32_t> frame(pitch*height,0xff12263a);
  unsigned calls=0;
  auto draw = [&](void* p,uint64_t bits,uint32_t color) {
    ++calls;
    const unsigned w = bits&65535, h=(bits>>16)&65535;
    assert(bits>>32 == pitch*4 && color==fill);
    assert(w && h && w<=256 && h<=256);
    for(unsigned y=0;y<h;++y)
      for(unsigned x=0;x<w;++x)
        static_cast<uint32_t*>(p)[y*pitch+x]=color;
    return true;
  };
  auto* start=frame.data()+pitch*7+9;
  assert(sefar_page::Try(start,fill,528,pitch*4,312,draw));
  assert(calls==6);
  for(unsigned y=0;y<height;++y)
    for(unsigned x=0;x<pitch;++x)
      assert(frame[y*pitch+x]==((y>=7 && y<319 && x>=9 && x<537)?fill:0xff12263a));
  assert(!sefar_page::Try(start,fill,528,512,312,draw));
  assert(!sefar_page::Try(start,fill&0xffffff,528,pitch*4,312,draw));
  assert(!sefar_page::Try(start,fill,127,pitch*4,128,draw));
  assert(calls==6);
  calls=0;
  assert(!sefar_page::Try(start,fill,528,pitch*4,312,
    [&](void*,uint64_t,uint32_t){return ++calls!=3;}));
  assert(calls==3);
}
