// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Socket-pair test of the desktop protocol. No host display is opened.
#include "sefar_display.h"

#include <sys/socket.h>
#include <sys/uio.h>
#include <unistd.h>
#include <cassert>
#include <cstring>

#include <array>
#include <cstdio>
#include <vector>

using ui::sefar::Display;
using ui::sefar::Event;

void Send(int fd, std::vector<uint32_t> words) {
  assert(write(fd, words.data(), words.size() * 4) ==
         ssize_t(words.size() * 4));
}

void Global(int fd, uint32_t name, const char* interface) {
  uint32_t len = std::strlen(interface) + 1;
  std::vector<uint32_t> words(5 + (len + 3) / 4, 0);
  words[0] = 2;
  words[1] = words.size() << 18;
  words[2] = name;
  words[3] = len;
  std::memcpy(&words[4], interface, len);
  words.back() = 4;
  Send(fd, words);
}

void TestDisplay(bool appearance, bool text) {
  int fds[2];
  assert(!socketpair(AF_UNIX, SOCK_STREAM, 0, fds));
  int fd = fds[0];
  Display display;
  assert(display.Attach(fds[1]));
  std::array<uint32_t, 512> words{};
  assert(read(fd, words.data(), sizeof(words)) == 24);
  assert(words[0] == 1 && words[1] == (12 << 16 | 1) && words[2] == 2 &&
         words[5] == 3);
  Global(fd, 1, "wl_compositor");
  Global(fd, 2, "wl_shm");
  Global(fd, 3, "xdg_wm_base");
  Global(fd, 4, "wl_seat");
  if (appearance)
    Global(fd, 10, "sefar_appearance_v1");
  if (text)
    Global(fd, 11, "sefar_text_v1");
  Send(fd, {3, 12 << 16, 100});
  std::vector<Event> events;
  assert(display.Pump(events) && !display.Ready());
  auto count = read(fd, words.data(), sizeof(words));
  assert(count > 0 && words[0] == 2);
  bool committed = false;
  for (size_t i = 0; i < size_t(count) / 4;) {
    if (words[i] == 8 && words[i + 1] == (8 << 16 | 6))
      committed = true;
    auto step = words[i + 1] >> 18;
    assert(step >= 2);
    i += step;
  }
  assert(committed);
  Send(fd, {10, 20 << 16, 800, 600, 0, 9, 12 << 16});
  assert(display.Pump(events) && !display.Ready());
  Send(fd, {1234, 11, 20 << 16 | 2, 22});
  assert(display.Pump(events) && display.Ready());
  assert(read(fd, words.data(), sizeof(words)) == 12);
  assert(words[0] == 9 && words[1] == (12 << 16 | 4) && words[2] == 1234);
  display.SetTitle("Sefar Browser - Drawing interface");
  display.SetTitle("Sefar Browser - Drawing interface");
  assert(display.Pump(events));
  count = read(fd, words.data(), sizeof(words));
  assert(count > 12 && words[0] == 10 && (words[1] & 65535) == 2);
  assert((words[1] >> 16) == size_t(count));
  assert(std::strcmp(reinterpret_cast<char*>(&words[3]),
                     "Sefar Browser - Drawing interface") == 0);
  Send(fd, {42 * 256, 12 * 256, 12, 24 << 16 | 3, 1, 2, 30, 1});
  assert(display.Pump(events));
  assert(events.size() == 3 && events[0].kind == Event::kResize &&
         events[0].a == 800);
  assert(events[1].kind == Event::kMove && events[1].a == 42 &&
         events[1].b == 12);
  assert(events[2].kind == Event::kKey && events[2].a == 30);
  if (appearance) {
    events.clear();
    Send(fd, {13, 16 << 16, 1, 0x234567, 13, 16 << 16, 0, 0x345678});
    assert(display.Pump(events));
    assert(events.size() == 2 && events[0].kind == Event::kAppearance &&
           events[0].a == 1 && events[0].b == 0x234567 &&
           events[1].a == 0 && events[1].b == 0x345678);
  }
  if (text) {
    events.clear();
    // Sheen on the A key, an alef with hamza of unknown key, and a broken
    // text that is left out.
    Send(fd, {14, 20 << 16, 30, 3, 0x00b4d8, 14, 20 << 16, 0, 3, 0x00a3d8,
              14, 20 << 16, 30, 3, 0x0041d8});
    assert(display.Pump(events));
    assert(events.size() == 2 && events[0].kind == Event::kText &&
           events[0].a == 0x634 && events[0].b == 30 && events[1].a == 0x623 &&
           events[1].b == 0);
  }
  const uint32_t buffer = text ? 16 : appearance ? 15 : 14;
  assert(!display.Begin(4096, 4096) && !display.Begin(-1, 1));
  auto* pixels = static_cast<uint32_t*>(display.Begin(200, 100));
  assert(pixels);
  assert(!display.HasFrame(200, 100));
  assert(!display.Commit(0, 0, 40, 10));
  pixels[0] = 0xffaabbcc;
  assert(display.Commit() && !display.Ready() && !display.Begin(200, 100));
  iovec io{words.data(), sizeof(words)};
  msghdr message{};
  alignas(cmsghdr) std::array<char, 64> control{};
  message.msg_iov = &io;
  message.msg_iovlen = 1;
  message.msg_control = control.data();
  message.msg_controllen = control.size();
  assert(recvmsg(fd, &message, 0) > 0);
  assert(words[0] == 5 && words[2] == buffer - 1 && words[3] == 80000);
  cmsghdr* header = CMSG_FIRSTHDR(&message);
  assert(header && header->cmsg_type == SCM_RIGHTS);
  int shared;
  std::memcpy(&shared, CMSG_DATA(header), sizeof(shared));
  uint32_t pixel;
  assert(pread(shared, &pixel, 4, 0) == 4 && pixel == 0xffaabbcc);
  close(shared);
  Send(fd, {buffer, 8 << 16});
  assert(display.Pump(events) && display.Ready());
  assert(display.Begin(200, 100) == pixels);
  assert(display.HasFrame(200, 100) && !display.HasFrame(300, 100));
  assert(!display.Commit(-1, 2, 1, 1) && !display.Commit(1, 1, 0, 10));
  assert(!display.Commit(198, 50, 3, 2) && !display.Commit(10, 99, 1, 2));
  assert(display.Commit(11, 12, 30, 18));
  assert(recv(fd, words.data(), 52, MSG_WAITALL) == 52);
  assert(words[5] == 8 && words[6] == (24 << 16 | 2));
  assert(words[7] == 11 && words[8] == 12 && words[9] == 30 && words[10] == 18);
  Send(fd, {buffer, 8 << 16});
  assert(display.Pump(events) && display.Ready());
  events.clear();
  Send(fd, {10, 20 << 16, 1920, 1080, 0, 9, 12 << 16, 1235,
            10, 20 << 16, 3840, 2160, 0, 9, 12 << 16, 1236});
  assert(display.Pump(events));
  assert(events.size() == 1 && events[0].kind == Event::kResize &&
         events[0].a == 3840 && events[0].b == 2160);
  assert(read(fd, words.data(), sizeof(words)) == 24);
  assert(words[2] == 1235 && words[5] == 1236);
  Send(fd, {1, 4 << 16});
  assert(!display.Pump(events));
  close(fd);
}

// Reads what the program sent, and the descriptor that came with it.
size_t Receive(int fd, std::array<uint32_t, 512>& words, int* passed) {
  iovec io{words.data(), sizeof(words)};
  msghdr message{};
  alignas(cmsghdr) std::array<char, 128> control{};
  message.msg_iov = &io;
  message.msg_iovlen = 1;
  message.msg_control = control.data();
  message.msg_controllen = control.size();
  const ssize_t n = recvmsg(fd, &message, 0);
  assert(n > 0);
  *passed = -1;
  if (cmsghdr* header = CMSG_FIRSTHDR(&message))
    std::memcpy(passed, CMSG_DATA(header), sizeof(int));
  return size_t(n) / 4;
}

void SendWith(int fd, std::vector<uint32_t> words, int passed) {
  iovec io{words.data(), words.size() * 4};
  msghdr message{};
  alignas(cmsghdr) std::array<char, CMSG_SPACE(sizeof(int))> control{};
  message.msg_iov = &io;
  message.msg_iovlen = 1;
  message.msg_control = control.data();
  message.msg_controllen = control.size();
  cmsghdr* header = CMSG_FIRSTHDR(&message);
  header->cmsg_level = SOL_SOCKET;
  header->cmsg_type = SCM_RIGHTS;
  header->cmsg_len = CMSG_LEN(sizeof(int));
  std::memcpy(CMSG_DATA(header), &passed, sizeof(int));
  assert(sendmsg(fd, &message, 0) == ssize_t(words.size() * 4));
}

std::vector<uint32_t> Words(uint32_t id, uint16_t op, const char* text) {
  const uint32_t len = std::strlen(text) + 1;
  std::vector<uint32_t> words(3 + (len + 3) / 4, 0);
  words[0] = id;
  words[1] = words.size() << 18 | op;
  words[2] = len;
  std::memcpy(&words[3], text, len);
  return words;
}

void TestClipboard() {
  constexpr char kText[] = "text/plain;charset=utf-8";
  constexpr uint32_t kOffer = 0xff000000, kSource = 0x100000;
  int fds[2], pipes[2];
  assert(!socketpair(AF_UNIX, SOCK_STREAM, 0, fds));
  const int fd = fds[0];
  Display display;
  assert(display.Attach(fds[1]));
  Global(fd, 1, "wl_compositor");
  Global(fd, 2, "wl_shm");
  Global(fd, 3, "xdg_wm_base");
  Global(fd, 4, "wl_seat");
  Global(fd, 9, "wl_data_device_manager");
  Send(fd, {3, 12 << 16, 100});
  std::vector<Event> events;
  assert(!display.HasClipboard());
  assert(display.Pump(events) && display.HasClipboard());
  std::array<uint32_t, 512> words{};
  int passed;
  size_t count = Receive(fd, words, &passed);
  // The last request: get_data_device(16, seat).
  assert(words[count - 4] == 15 && words[count - 3] == (16 << 16 | 1) &&
         words[count - 2] == 16 && words[count - 1] == 7);
  // The keymap's descriptor is taken from the queue and closed.
  assert(!pipe(pipes));
  SendWith(fd, {12, 16 << 16, 1, 100}, pipes[1]);
  close(pipes[1]);
  assert(display.Pump(events) && events.empty());
  char byte;
  assert(read(pipes[0], &byte, 1) == 0);
  close(pipes[0]);
  // Nothing to paste yet.
  assert(!display.Paste(dup(fd)));
  // An offer without text, then one with it.
  Send(fd, {16, 12 << 16, kOffer});
  Send(fd, Words(kOffer, 0, "image/png"));
  Send(fd, {16, 12 << 16 | 5, kOffer});
  assert(display.Pump(events));
  assert(events.size() == 1 && events[0].kind == Event::kOffer && !events[0].a);
  events.clear();
  Send(fd, {16, 12 << 16, kOffer + 1});
  Send(fd, Words(kOffer + 1, 0, kText));
  Send(fd, {16, 12 << 16 | 5, kOffer + 1});
  assert(display.Pump(events));
  assert(events.size() == 1 && events[0].kind == Event::kOffer && events[0].a);
  events.clear();
  count = Receive(fd, words, &passed);  // the first offer is given back
  assert(count == 2 && words[0] == kOffer && words[1] == (8 << 16 | 2));
  assert(!pipe(pipes));
  assert(display.Paste(pipes[1]));
  Receive(fd, words, &passed);
  assert(words[0] == kOffer + 1 && (words[1] & 0xffff) == 1 && passed >= 0 &&
         !std::strcmp(reinterpret_cast<char*>(&words[3]), kText));
  assert(write(passed, "hello", 5) == 5);
  close(passed);
  char text[8];
  assert(read(pipes[0], text, 8) == 5 && read(pipes[0], text, 8) == 0);
  close(pipes[0]);
  // Copying: a source with its kinds, the selection, then send.
  display.Copy();
  assert(display.Pump(events));
  count = Receive(fd, words, &passed);
  assert(words[0] == 15 && words[1] == 12 << 16 && words[2] == kSource);
  assert(words[count - 4] == 16 && words[count - 3] == (16 << 16 | 1) &&
         words[count - 2] == kSource);
  assert(!pipe(pipes));
  SendWith(fd, Words(kSource, 1, kText), pipes[1]);
  close(pipes[1]);
  assert(display.Pump(events));
  assert(events.size() == 1 && events[0].kind == Event::kSend);
  assert(write(events[0].a, "copied", 6) == 6);
  close(events[0].a);
  assert(read(pipes[0], text, 8) == 6);
  close(pipes[0]);
  events.clear();
  // The older of two copies is dropped without a word, the newest told.
  display.Copy();
  Send(fd, {kSource, 8 << 16 | 2});
  assert(display.Pump(events) && events.empty());
  Send(fd, {kSource + 1, 8 << 16 | 2});
  assert(display.Pump(events));
  assert(events.size() == 1 && events[0].kind == Event::kCancelled);
  events.clear();
  // The whole screen, and back.
  Receive(fd, words, &passed);
  display.SetFullscreen(true);
  assert(display.Pump(events));
  count = Receive(fd, words, &passed);
  assert(count == 3 && words[0] == 10 && words[1] == (12 << 16 | 11));
  Send(fd, {10, 28 << 16, 1280, 800, 8, 1, 2, 9, 12 << 16, 5});
  assert(display.Pump(events));
  assert(events.size() == 2 && events[0].kind == Event::kFull && events[0].a &&
         events[1].kind == Event::kResize);
  events.clear();
  Send(fd, {10, 24 << 16, 1280, 760, 4, 1, 9, 12 << 16, 6});
  assert(display.Pump(events));
  assert(events.size() == 2 && events[0].kind == Event::kFull && !events[0].a);
  // A send without a descriptor breaks the connection.
  Send(fd, Words(kSource, 1, kText));
  assert(!display.Pump(events));
  close(fd);
}

int main() {
  alarm(10);
  TestDisplay(false, false);
  TestDisplay(true, false);
  TestDisplay(true, true);
  TestClipboard();
  puts("Sefar Display wire, appearance, Arabic letters, clipboard, full screen, damage, resize, input, shm, release and invalid header passed");
}
