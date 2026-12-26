// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#ifndef MEDIA_AUDIO_SEFAR_AUDIO_SINK_H_
#define MEDIA_AUDIO_SEFAR_AUDIO_SINK_H_

#include <errno.h>
#include <sys/socket.h>
#include <sys/un.h>

#include <string>
#include <utility>

#include "base/containers/span.h"
#include "base/files/scoped_file.h"
#include "base/strings/string_number_conversions.h"

namespace media {

// One SAU1 stream per connection. Retain at most one buffer so a slow mixer
// cannot block the audio thread or grow the queue without bound.
class SefarAudioSink {
 public:
  bool Open(int rate, int channels) {
    sockaddr_un endpoint = {AF_UNIX, "/run/audio/0"};
    base::ScopedFD socket_fd(socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0));
    if (!socket_fd.is_valid() ||
        connect(socket_fd.get(), reinterpret_cast<sockaddr*>(&endpoint),
                sizeof(endpoint)) < 0)
      return false;
    return Attach(std::move(socket_fd), rate, channels);
  }

  bool Attach(base::ScopedFD fd, int rate, int channels) {
    if (!fd.is_valid() || rate < 8000 || rate > 192000 ||
        (channels != 1 && channels != 2))
      return false;
    socket_ = std::move(fd);
    pending_ = "SAU1 play " + base::NumberToString(rate) + " " +
               base::NumberToString(channels) + " 16 Sefar Browser\n";
    return Drain();
  }

  bool ready() const { return pending_.empty(); }

  bool Write(base::span<const int16_t> samples) {
    if (!ready() || !socket_.is_valid())
      return false;
    pending_.assign(reinterpret_cast<const char*>(samples.data()),
                    samples.size_bytes());
    return Drain();
  }

  bool Drain() {
    while (!pending_.empty()) {
      ssize_t count = send(socket_.get(), pending_.data(), pending_.size(),
                           MSG_DONTWAIT | MSG_NOSIGNAL);
      if (count < 0 && errno == EINTR)
        continue;
      if (count < 0 && (errno == EAGAIN || errno == EWOULDBLOCK))
        return true;
      if (count <= 0)
        return false;
      pending_.erase(0, count);
    }
    return true;
  }

 private:
  base::ScopedFD socket_;
  std::string pending_;
};

}  // namespace media
#endif
