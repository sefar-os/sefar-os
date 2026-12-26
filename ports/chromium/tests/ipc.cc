// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <unistd.h>

#include <string_view>
#include <utility>
#include <vector>

#include "base/base_paths.h"
#include "base/files/file_path.h"
#include "base/files/scoped_file.h"
#include "base/path_service.h"
#include "base/process/launch.h"
#include "media/audio/sefar_audio_sink.h"
#include "mojo/public/cpp/platform/socket_utils_posix.h"
#include "ui/gfx/native_pixmap_handle.h"

namespace {
constexpr size_t kSize = 4096;
constexpr int kChannel = 23;
constexpr uint32_t kInput = 0xff334455;
constexpr uint32_t kOutput = 0xff667788;

int Receive() {
  if (fcntl(STDIN_FILENO, F_GETFD) != -1 || errno != EBADF)
    return 14;
  if (socket(AF_INET, SOCK_STREAM, 0) != -1 || errno != EACCES)
    return 15;
  char tag = 0;
  std::vector<base::ScopedFD> fds;
  if (mojo::SocketRecvmsg(kChannel, &tag, 1, &fds, true) != 1 ||
      tag != 'S' || fds.size() != 1 ||
      fcntl(fds.front().get(), F_GETFD) != FD_CLOEXEC)
    return 10;
  void* memory = mmap(nullptr, kSize, PROT_READ | PROT_WRITE, MAP_SHARED,
                      fds.front().get(), 0);
  fds.clear();
  if (memory == MAP_FAILED)
    return 11;
  auto* pixel = static_cast<volatile uint32_t*>(memory);
  if (*pixel != kInput)
    return 12;
  *pixel = kOutput;
  return munmap(memory, kSize) == 0 ? 0 : 13;
}
}  // namespace

int main(int argc, char** argv) {
  if (argc == 2 && std::string_view(argv[1]) == "--receive")
    return Receive();
  if (argc == 2 && std::string_view(argv[1]) == "--wait") {
    const long parent = getppid();
    if (parent <= 0 ||
        syscall(__NR_terminate, parent, 0L, 0L, 0L, 0L, 0L) != -1 ||
        errno != EACCES)
      return 16;
    if (write(kChannel, "R", 1) != 1)
      return 17;
    char byte;
    read(kChannel, &byte, 1);
    return 18;
  }
  int sockets[2];
  if (socketpair(AF_UNIX, SOCK_STREAM, 0, sockets))
    return 1;
  base::ScopedFD local(sockets[0]), remote(sockets[1]);
  base::FilePath path;
  if (!base::PathService::Get(base::FILE_EXE, &path) ||
      path.value() != "/lib/c-tests/sefar-ipc-test")
    return 9;
  base::LaunchOptions options;
  options.sefar_worker = true;
  options.fds_to_remap.emplace_back(remote.get(), kChannel);
  auto process = base::LaunchProcess(
      std::vector<std::string>{path.value(), "--receive"}, options);
  if (!process.IsValid())
    return 2;
  pid_t child = process.Pid();
  remote.reset();
  base::ScopedFD fd(syscall(__NR_memfd_create, "sefar-pixmap", 1L, 0L, 0L, 0L, 0L));
  if (!fd.is_valid() || ftruncate(fd.get(), kSize))
    return 3;
  void* memory = mmap(nullptr, kSize, PROT_READ | PROT_WRITE, MAP_SHARED,
                      fd.get(), 0);
  if (memory == MAP_FAILED)
    return 4;
  auto* pixel = static_cast<volatile uint32_t*>(memory);
  *pixel = kInput;
  gfx::NativePixmapHandle handle;
  handle.planes.emplace_back(128, 0, kSize, std::move(fd));
  auto clone = gfx::CloneHandleForIPC(handle);
  handle.planes.clear();
  if (clone.planes.size() != 1 || clone.planes.front().stride != 128 ||
      clone.planes.front().size != kSize || clone.planes.front().offset != 0)
    return 5;
  std::vector<base::ScopedFD> fds;
  fds.push_back(std::move(clone.planes.front().fd));
  char tag = 'S';
  iovec io = {&tag, 1};
  if (mojo::SendmsgWithHandles(local.get(), &io, 1, fds) != 1)
    return 6;
  fds.clear();
  local.reset();
  int status;
  if (waitpid(child, &status, 0) != child || !WIFEXITED(status))
    return 7;
  if (WEXITSTATUS(status))
    return WEXITSTATUS(status);
  if (*pixel != kOutput || munmap(memory, kSize))
    return 8;
  puts("[Sefar] Mojo and NativePixmap IPC passed");
  if (socketpair(AF_UNIX, SOCK_STREAM, 0, sockets))
    return 19;
  local.reset(sockets[0]);
  remote.reset(sockets[1]);
  options.fds_to_remap = {{remote.get(), kChannel}};
  auto worker = base::LaunchProcess(
      std::vector<std::string>{path.value(), "--wait"}, options);
  if (!worker.IsValid())
    return 20;
  remote.reset();
  if (read(local.get(), &tag, 1) != 1 || tag != 'R')
    return 21;
  if (!worker.Terminate(0, true) ||
      waitpid(worker.Pid(), &status, WNOHANG) != -1 || errno != ECHILD)
    return 22;
  puts("[Sefar] worker termination and reap passed");
  if (socketpair(AF_UNIX, SOCK_STREAM, 0, sockets))
    return 23;
  local.reset(sockets[0]);
  media::SefarAudioSink sink;
  constexpr int16_t samples[] = {0x1234, -2, 0, 32767};
  if (!sink.Attach(base::ScopedFD(sockets[1]), 48000, 2) ||
      !sink.Write(samples) || !sink.ready())
    return 24;
  constexpr char expected[] =
      "SAU1 play 48000 2 16 Sefar Browser\n\x34\x12\xfe\xff\0\0\xff\x7f";
  std::string packet(sizeof(expected) - 1, '\0');
  base::span<char> remaining(packet);
  while (!remaining.empty()) {
    ssize_t received = read(local.get(), remaining.data(), remaining.size());
    if (received <= 0)
      return 25;
    remaining = remaining.subspan(static_cast<size_t>(received));
  }
  if (packet != std::string_view(expected, sizeof(expected) - 1))
    return 26;
  puts("[Sefar] SAU1 stereo PCM passed");
  return 0;
}
