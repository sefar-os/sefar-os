// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Diskless integration test against the desktop's real Wayland server.
#include "../ozone/sefar_display.h"
#include <algorithm>
#include <cstdio>
#include <time.h>

int main() {
  using namespace ui::sefar;
  Display display;
  if (!display.Open()) {
    perror("Sefar display connect");
    return 1;
  }
  bool moved = false, clicked = false, key = false, closed = false;
  int frames = 0;
  for (int tick = 0; tick < 3000; ++tick) {
    std::vector<Event> events;
    if (!display.Pump(events)) {
      perror("Sefar display pump");
      return 2;
    }
    for (const auto& e : events) {
      moved |= e.kind == Event::kMove && e.a == 12 && e.b == 16;
      clicked |= e.kind == Event::kButton && e.a == 0x110 && e.b == 1;
      key |= e.kind == Event::kKey && e.a == 30 && e.b == 1;
      closed |= e.kind == Event::kClose;
    }
    if (display.Ready()) {
      if (frames == 2 && closed) return 0;
      if (!frames || (frames == 1 && moved && clicked && key)) {
        const int width = frames ? 240 : 200;
        auto* pixels = static_cast<uint32_t*>(display.Begin(width, 100));
        if (!pixels) return 3;
        std::fill_n(pixels, width * 100, frames ? 0xffea7825 : 0xff0c213d);
        if (!display.Commit()) return 4;
        ++frames;
      }
    }
    const timespec delay = {0, 5000000};
    nanosleep(&delay, nullptr);
  }
  printf("Sefar display timeout frames=%d move=%d button=%d key=%d close=%d\n",
         frames, moved, clicked, key, closed);
  return 5;
}
