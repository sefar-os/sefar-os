// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Sefar desktop's wl_shm client. One connection per toplevel.
#ifndef UI_OZONE_PLATFORM_SEFAR_SEFAR_DISPLAY_H_
#define UI_OZONE_PLATFORM_SEFAR_SEFAR_DISPLAY_H_

#include <cstdint>
#include <deque>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace ui::sefar {

struct Event {
  enum Kind { kResize, kClose, kMove, kLeave, kButton, kFocus, kKey, kMods, kWheel, kAppearance, kText,
              // The desktop gives or takes the whole screen (a).
              kFull,
              // The clipboard holds text of another program (a).
              kOffer,
              // What this program copied: write it to descriptor a and close
              // it; or something else has been copied since.
              kSend, kCancelled };
  Kind kind;
  int a = 0;
  int b = 0;
};

class Display {
 public:
  Display() = default;
  Display(const Display&) = delete;
  Display& operator=(const Display&) = delete;
  ~Display();
  void SetTitle(std::string title);
  bool Open();
  bool Attach(int connected_socket);
  bool Pump(std::vector<Event>& events);
  bool Ready() const { return configured_ && !busy_ && out_.empty(); }
  // Only writable between release and the next commit.
  void* Begin(int width, int height);
  // The whole screen, or back. The answer comes as kFull.
  void SetFullscreen(bool on);
  // The clipboard. Copy: this program has text; it is asked for by kSend.
  // Paste: the desktop writes its text to `fd`, which is taken over.
  bool HasClipboard() const;
  void Copy();
  bool Paste(int fd);
  bool Commit();
  bool Commit(int x, int y, int width, int height);
  bool HasFrame(int w, int h) const {
    return committed_ && width_ == w && height_ == h;
  }

 private:
  void Request(uint32_t id,
               uint16_t opcode,
               std::initializer_list<uint32_t> args);
  void Text(uint32_t id,
            uint16_t opcode,
            std::string_view text,
            uint32_t name = 0,
            uint32_t version = 0,
            uint32_t object = 0);
  bool Flush();
  bool Handle(uint32_t id,
              uint16_t opcode,
              std::span<const uint32_t> args,
              std::vector<Event>& events);
  void Unmap();

  std::string title_ = "Sefar Browser";
  bool toplevel_ = false;
  int fd_ = -1;
  std::vector<int> send_fds_;
  std::deque<int> received_;
  std::vector<uint8_t> in_;
  std::vector<uint32_t> out_;
  size_t sent_ = 0;
  uint32_t globals_ = 0;
  uint32_t source_ = 0;
  uint32_t offer_ = 0;
  uint32_t next_offer_ = 0;
  bool offer_text_ = false;
  bool full_ = false;
  bool configured_ = false;
  bool busy_ = false;
  bool committed_ = false;
  uint32_t buffer_ = 0;
  int width_ = 0;
  int height_ = 0;
  uintptr_t address_ = 0;
};

}  // namespace ui::sefar
#endif
