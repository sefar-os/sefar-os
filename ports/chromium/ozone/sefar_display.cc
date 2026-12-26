// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#include "sefar_display.h"

#include <errno.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <sys/un.h>
#include <unistd.h>
#if defined(__sefar__)
#include <sys/syscall.h>
#endif

#include <algorithm>
#include <array>
#include <cstdlib>
#include <cstring>

namespace ui::sefar {
namespace {
constexpr uint32_t kRegistry = 2, kSync = 3, kCompositor = 4, kShm = 5, kWm = 6,
                   kSeat = 7, kSurface = 8, kXdg = 9, kTop = 10, kPointer = 11,
                   kKeyboard = 12, kAppearance = 13, kText = 14, kData = 15,
                   kDevice = 16, kSources = 0x100000;
constexpr std::string_view kUtf8 = "text/plain;charset=utf-8";
constexpr size_t kQueueLimit = 256 * 1024;
bool Fits(int w, int h) {
  return w > 0 && h > 0 && w <= 4096 && h <= 4096 && w * h <= (9 << 20);
}
// The only character of a short UTF-8 text, 0: not one, or not of the
// basic plane.
int Letter(std::span<const uint8_t> text) {
  const int lead = text[0];
  const size_t length = lead < 0x80 ? 1 : lead >> 5 == 6 ? 2 : lead >> 4 == 14 ? 3 : 0;
  if (!length || text.size() != length)
    return 0;
  int code = length == 1 ? lead : lead & (0xff >> (length + 1));
  for (const uint8_t next : text.subspan(1)) {
    if (next >> 6 != 2)
      return 0;
    code = code << 6 | (next & 0x3f);
  }
  return code >= 0xd800 && code < 0xe000 ? 0 : code;
}
}  // namespace

Display::~Display() {
  Unmap();
  for (int fd : send_fds_)
    close(fd);
  for (int fd : received_)
    close(fd);
  if (fd_ >= 0)
    close(fd_);
}

void Display::SetTitle(std::string title) {
  if (title_ == title)
    return;
  title_ = title;
  if (toplevel_)
    Text(kTop, 2, title_);
}

bool Display::Open() {
  if (fd_ >= 0)
    return false;
  sockaddr_un addr{};
  addr.sun_family = AF_UNIX;
  constexpr char path[] = "/run/wayland-0";
  static_assert(sizeof(path) <= sizeof(addr.sun_path));
  std::memcpy(addr.sun_path, path, sizeof(path));
#ifdef SOCK_CLOEXEC
  int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
#else
  int fd = socket(AF_UNIX, SOCK_STREAM, 0);
#endif
  if (fd < 0)
    return false;
  if (connect(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) < 0) {
    close(fd);
    return false;
  }
  return Attach(fd);
}

bool Display::Attach(int fd) {
  if (fd < 0 || fd_ >= 0)
    return false;
  fd_ = fd;
  Request(1, 1, {kRegistry});
  Request(1, 0, {kSync});
  return Flush();
}

void Display::Request(uint32_t id,
                      uint16_t op,
                      std::initializer_list<uint32_t> args) {
  out_.push_back(id);
  out_.push_back(((args.size() + 2) << 18) | op);
  out_.insert(out_.end(), args.begin(), args.end());
}

void Display::Text(uint32_t id,
                   uint16_t op,
                   std::string_view text,
                   uint32_t name,
                   uint32_t version,
                   uint32_t object) {
  const auto start = out_.size();
  Request(id, op, {});
  if (object)
    out_.push_back(name);
  out_.push_back(text.size() + 1);
  auto offset = out_.size();
  out_.resize(offset + (text.size() + 4) / 4, 0);
  std::memcpy(&out_[offset], text.data(), text.size());
  if (object) {
    out_.push_back(version);
    out_.push_back(object);
  }
  out_[start + 1] = ((out_.size() - start) << 18) | op;
}

bool Display::Flush() {
  auto data = std::as_writable_bytes(std::span(out_));
  if (data.size() > kQueueLimit)
    return false;
  while (sent_ < data.size()) {
    auto tail = data.subspan(sent_);
    iovec io{tail.data(), tail.size()};
    msghdr msg{};
    msg.msg_iov = &io;
    msg.msg_iovlen = 1;
    alignas(cmsghdr) std::array<char, 128> control{};
    if (const size_t size = send_fds_.size() * sizeof(int)) {
      if (CMSG_SPACE(size) > control.size())
        return false;
      msg.msg_control = control.data();
      msg.msg_controllen = CMSG_SPACE(size);
      cmsghdr* header = CMSG_FIRSTHDR(&msg);
      header->cmsg_level = SOL_SOCKET;
      header->cmsg_type = SCM_RIGHTS;
      header->cmsg_len = CMSG_LEN(size);
      std::memcpy(CMSG_DATA(header), send_fds_.data(), size);
    }
    ssize_t n = sendmsg(fd_, &msg, MSG_DONTWAIT | MSG_NOSIGNAL);
    if (n < 0 && errno == EINTR)
      continue;
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK))
      return true;
    if (n <= 0)
      return false;
    for (int fd : send_fds_)
      close(fd);
    send_fds_.clear();
    sent_ += n;
  }
  out_.clear();
  sent_ = 0;
  return true;
}

bool Display::Pump(std::vector<Event>& events) {
  std::array<uint8_t, 16384> chunk;
  iovec io{chunk.data(), chunk.size()};
  alignas(cmsghdr) std::array<char, 256> control{};
  msghdr msg{};
  msg.msg_iov = &io;
  msg.msg_iovlen = 1;
  msg.msg_control = control.data();
  msg.msg_controllen = control.size();
  ssize_t n = recvmsg(fd_, &msg, MSG_DONTWAIT);
  if (n > 0) {
    for (cmsghdr* h = CMSG_FIRSTHDR(&msg); h; h = CMSG_NXTHDR(&msg, h)) {
      if (h->cmsg_level != SOL_SOCKET || h->cmsg_type != SCM_RIGHTS)
        continue;
      for (size_t i = 0; i < (h->cmsg_len - CMSG_LEN(0)) / sizeof(int); i++) {
        int fd;
        std::memcpy(&fd, CMSG_DATA(h) + i * sizeof(int), sizeof(int));
        received_.push_back(fd);
      }
    }
  }
  if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR))
    return Flush();
  if (n <= 0 || in_.size() + n > kQueueLimit)
    return false;
  auto bytes = std::span(chunk).first(n);
  in_.insert(in_.end(), bytes.begin(), bytes.end());
  std::span<const uint8_t> remaining(in_);
  while (remaining.size() >= 8) {
    std::array<uint32_t, 2> header;
    std::memcpy(header.data(), remaining.data(), 8);
    size_t size = header[1] >> 16;
    if (size < 8 || size % 4)
      return false;
    if (remaining.size() < size)
      break;
    std::vector<uint32_t> args((size - 8) / 4);
    if (!args.empty())
      std::memcpy(args.data(), remaining.subspan(8).data(), size - 8);
    if (!Handle(header[0], header[1] & 0xffff, args, events))
      return false;
    remaining = remaining.subspan(size);
  }
  if (remaining.size() != in_.size()) {
    std::vector<uint8_t> tail(remaining.begin(), remaining.end());
    in_.swap(tail);
  }
  return Flush();
}

bool Display::Handle(uint32_t id,
                     uint16_t op,
                     std::span<const uint32_t> a,
                     std::vector<Event>& events) {
  if (!id || (id == 1 && op == 0))
    return false;
  if (id == kRegistry && op == 0) {
    if (a.size() < 4 || !a[1] || a[1] > 128 || a.size() != 3 + (a[1] + 3) / 4 ||
        !a.back())
      return false;
    std::string_view iface(reinterpret_cast<const char*>(&a[2]), a[1]);
    if (iface.back() != 0)
      return false;
    iface.remove_suffix(1);
    auto bind = [&](uint32_t object, uint32_t version) {
      if (!(globals_ & (1u << object))) {
        Text(kRegistry, 0, iface, a[0], std::min(version, a.back()), object);
        globals_ |= 1u << object;
      }
    };
    if (iface == "wl_compositor")
      bind(kCompositor, 4);
    else if (iface == "wl_shm")
      bind(kShm, 1);
    else if (iface == "xdg_wm_base")
      bind(kWm, 2);
    else if (iface == "wl_seat")
      bind(kSeat, 5);
    else if (iface == "sefar_appearance_v1" && !toplevel_)
      bind(kAppearance, 1);
    else if (iface == "sefar_text_v1" && !toplevel_)
      bind(kText, 1);
    else if (iface == "wl_data_device_manager" && !toplevel_)
      bind(kData, 1);
  } else if (id == kDevice && HasClipboard()) {
    if (op == 0 && a.size() == 1 && a[0]) {  // data_offer
      next_offer_ = a[0];
      offer_text_ = false;
    } else if (op == 5 && a.size() == 1) {  // selection
      if (offer_ && offer_ != a[0])
        Request(offer_, 2, {});
      offer_ = a[0];
      events.push_back({Event::kOffer, offer_ && offer_text_});
    }
  } else if (id == next_offer_ && next_offer_ && op == 0) {
    if (a.empty() || a[0] < 1 || a.size() != 1 + (a[0] + 3) / 4)
      return false;
    if (std::string_view(reinterpret_cast<const char*>(&a[1]), a[0] - 1) == kUtf8)
      offer_text_ = true;
  } else if (id >= kSources && id <= source_ && op == 1) {  // send(kind, fd)
    if (received_.empty())
      return false;
    events.push_back({Event::kSend, received_.front()});
    received_.pop_front();
  } else if (id >= kSources && id <= source_ && op == 2) {  // cancelled
    Request(id, 1, {});
    if (id == source_)
      events.push_back({Event::kCancelled});
  } else if (id == kAppearance && (globals_ & (1u << kAppearance))) {
    if (op || a.size() != 2 || a[0] > 1 || a[1] > 0xffffff)
      return false;
    events.push_back({Event::kAppearance, int(a[0]), int(a[1])});
  } else if (id == kText && (globals_ & (1u << kText))) {
    // typed(key, text): one letter that no US key types.
    if (op || a.size() < 3 || a[1] < 2 || a[1] > 5 ||
        a.size() != 2 + (a[1] + 3) / 4)
      return false;
    if (const int letter = Letter(std::span(
            reinterpret_cast<const uint8_t*>(&a[2]), a[1] - 1)))
      events.push_back({Event::kText, letter, int(a[0])});
  } else if (id == kSync && op == 0) {
    constexpr unsigned required =
        (1u << kCompositor) | (1u << kShm) | (1u << kWm);
    if ((globals_ & required) != required)
      return false;
    Request(kCompositor, 0, {kSurface});
    Request(kWm, 2, {kXdg, kSurface});
    Request(kXdg, 1, {kTop});
    toplevel_ = true;
    Text(kTop, 2, title_);
    Text(kTop, 3, "org.sefar.browser");
    Request(kSurface, 6, {});
    if (globals_ & (1u << kSeat)) {
      Request(kSeat, 0, {kPointer});
      Request(kSeat, 1, {kKeyboard});
      if (globals_ & (1u << kData))
        Request(kData, 1, {kDevice, kSeat});
    }
  } else if (id == kWm && !op && !a.empty()) {
    Request(kWm, 3, {a[0]});
  } else if (id == kXdg && !op && !a.empty()) {
    Request(kXdg, 4, {a[0]});
    configured_ = true;
  } else if (id == kTop && !op && a.size() >= 2 && Fits(a[0], a[1])) {
    bool full = false;
    for (size_t i = 3; i < a.size(); i++)
      full |= a[i] == 2;
    if (full != full_) {
      full_ = full;
      events.push_back({Event::kFull, full});
    }
    // A resize drag can deliver several configurations in one read.
    // Acknowledge every serial but lay out only the latest requested size.
    if (!events.empty() && events.back().kind == Event::kResize)
      events.pop_back();
    events.push_back({Event::kResize, int(a[0]), int(a[1])});
  } else if (id == kTop && op == 1) {
    events.push_back({Event::kClose});
  } else if (id == buffer_ && !op) {
    busy_ = false;
  } else if (id == kPointer) {
    if ((op == 0 && a.size() == 4) || (op == 2 && a.size() == 3))
      events.push_back(
          {Event::kMove, int(a[a.size() - 2]) / 256, int(a.back()) / 256});
    else if (op == 1)
      events.push_back({Event::kLeave});
    else if (op == 3 && a.size() == 4)
      events.push_back({Event::kButton, int(a[2]), int(a[3])});
    else if (op == 4 && a.size() == 3 && a[1] == 0)
      events.push_back({Event::kWheel, -(int(a[2]) / 256)});
  } else if (id == kKeyboard) {
    // The keymap is not needed: key codes follow the desktop's fixed US
    // layout (userspace/sdk/src/keys.rs).
    if (op == 0 && !received_.empty()) {
      close(received_.front());
      received_.pop_front();
    }
    if (op == 1 || op == 2)
      events.push_back({Event::kFocus, op == 1});
    else if (op == 3 && a.size() == 4)
      events.push_back({Event::kKey, int(a[2]), int(a[3])});
    else if (op == 4 && a.size() == 5)
      events.push_back({Event::kMods, int(a[1] | a[2])});
  }
  return true;
}

void Display::Unmap() {
  committed_ = false;
  if (address_)
    munmap(reinterpret_cast<void*>(address_), width_ * height_ * 4);
  address_ = 0;
}

void* Display::Begin(int w, int h) {
  if (!Ready() || !Fits(w, h))
    return nullptr;
  if (width_ == w && height_ == h)
    return reinterpret_cast<void*>(address_);
  const int bytes = w * h * 4;
#if defined(__sefar__)
  int fd = syscall(__NR_memfd_create, "sefar-display", 1L, 0L, 0L, 0L, 0L);
#else
  char path[] = "/tmp/sefar-display-XXXXXX";
  int fd = mkstemp(path);
  if (fd >= 0)
    unlink(path);
#endif
  if (fd < 0)
    return nullptr;
  void* ptr = MAP_FAILED;
  if (ftruncate(fd, bytes) == 0)
    ptr = mmap(nullptr, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
  if (ptr == MAP_FAILED) {
    close(fd);
    return nullptr;
  }
  if (buffer_) {
    Request(buffer_, 0, {});
    Request(buffer_ - 1, 1, {});
  }
  Unmap();
  address_ = reinterpret_cast<uintptr_t>(ptr);
  width_ = w;
  height_ = h;
  // The first pool follows the last of our own objects.
  buffer_ = buffer_                             ? buffer_ + 2
            : globals_ & (1u << kData)       ? kDevice + 2
            : globals_ & (1u << kText)       ? kText + 2
            : globals_ & (1u << kAppearance) ? kAppearance + 2
                                             : kKeyboard + 2;
  send_fds_.push_back(fd);
  Request(kShm, 0, {buffer_ - 1, uint32_t(bytes)});
  Request(buffer_ - 1, 0,
          {buffer_, 0, uint32_t(w), uint32_t(h), uint32_t(w * 4), 1});
  return ptr;
}

void Display::SetFullscreen(bool on) {
  if (!toplevel_)
    return;
  if (on)
    Request(kTop, 11, {0});
  else
    Request(kTop, 12, {});
}

bool Display::HasClipboard() const {
  constexpr uint32_t both = (1u << kData) | (1u << kSeat);
  return toplevel_ && (globals_ & both) == both;
}

void Display::Copy() {
  if (!HasClipboard())
    return;
  source_ = source_ ? source_ + 1 : kSources;
  Request(kData, 0, {source_});
  Text(source_, 0, kUtf8);
  Text(source_, 0, "text/plain");
  Text(source_, 0, "UTF8_STRING");
  Request(kDevice, 1, {source_, 0});
}

bool Display::Paste(int fd) {
  if (!HasClipboard() || !offer_ || !offer_text_ || send_fds_.size() > 8) {
    close(fd);
    return false;
  }
  send_fds_.push_back(fd);
  Text(offer_, 1, kUtf8);
  return Flush();
}

bool Display::Commit() {
  return Commit(0, 0, width_, height_);
}

bool Display::Commit(int x, int y, int w, int h) {
  if (!address_ || busy_ || x < 0 || y < 0 || w <= 0 || h <= 0 ||
      w > width_ - x || h > height_ - y ||
      (!committed_ && (w != width_ || h != height_)))
    return false;
  committed_ = true;
  Request(kSurface, 1, {buffer_, 0, 0});
  Request(kSurface, 2, {uint32_t(x), uint32_t(y), uint32_t(w), uint32_t(h)});
  Request(kSurface, 6, {});
  busy_ = true;
  return Flush();
}
}  // namespace ui::sefar
