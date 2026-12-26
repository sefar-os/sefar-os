// PCM to and from the Sefar audio service.
#include "media/audio/audio_manager_base.h"

#include <poll.h>
#include <sys/syscall.h>
#include <unistd.h>

#include <algorithm>
#include <memory>
#include <utility>
#include <vector>

#include "base/command_line.h"
#include "base/memory/raw_ptr.h"
#include "base/timer/timer.h"
#include "media/audio/audio_device_name.h"
#include "media/audio/fake_audio_manager.h"
#include "media/audio/sefar_audio_sink.h"
#include "media/base/audio_bus.h"
#include "media/base/audio_sample_types.h"
#include "media/base/media_switches.h"

namespace media {
namespace {

class SefarOutput final : public AudioOutputStream {
 public:
  SefarOutput(AudioManagerBase* manager, const AudioParameters& params)
      : manager_(manager), params_(params) {}

  bool Open() override {
    if (!params_.IsValid() || params_.IsBitstreamFormat() ||
        !sink_.Open(params_.sample_rate(), params_.channels()))
      return false;
    bus_ = AudioBus::Create(params_);
    samples_.resize(bus_->frames() * bus_->channels());
    return true;
  }

  void Start(AudioSourceCallback* callback) override {
    callback_ = callback;
    if (reopen_ && !sink_.Open(params_.sample_rate(), params_.channels())) {
      Fail();
      return;
    }
    reopen_ = false;
    timer_.Start(FROM_HERE, params_.GetBufferDuration(), this,
                 &SefarOutput::Render);
  }
  void Stop() override {
    timer_.Stop();
    callback_ = nullptr;
  }
  void Close() override {
    Stop();
    manager_->ReleaseOutputStream(this);
  }
  void Flush() override {
    // Reconnect to discard a partial frame without misaligning the stream.
    sink_ = SefarAudioSink();
    reopen_ = true;
  }
  void SetVolume(double value) override { volume_ = std::clamp(value, 0., 1.); }
  void GetVolume(double* value) override { *value = volume_; }

 private:
  void Render() {
    if (!sink_.Drain()) {
      Fail();
      return;
    }
    if (!sink_.ready())
      return;
    bus_->Zero();
    int frames = callback_->OnMoreData(params_.GetBufferDuration(),
                                        base::TimeTicks::Now(), {}, bus_.get());
    if (frames < 0 || frames > bus_->frames()) {
      Fail();
      return;
    }
    if (frames < bus_->frames())
      bus_->ZeroFramesPartial(frames, bus_->frames() - frames);
    bus_->Scale(volume_);
    bus_->ToInterleaved<SignedInt16SampleTypeTraits>(samples_);
    if (!sink_.Write(samples_))
      Fail();
  }

  void Fail() {
    timer_.Stop();
    callback_->OnError(AudioSourceCallback::ErrorType::kUnknown);
  }

  const raw_ptr<AudioManagerBase> manager_;
  const AudioParameters params_;
  raw_ptr<AudioSourceCallback> callback_ = nullptr;
  std::unique_ptr<AudioBus> bus_;
  std::vector<int16_t> samples_;
  double volume_ = 1;
  bool reopen_ = false;
  SefarAudioSink sink_;
  base::RepeatingTimer timer_;
};

// What the microphone hears: 48 kHz 16-bit mono from the service, which
// gives it only to a program the person has allowed.
class SefarInput final : public AudioInputStream {
 public:
  SefarInput(AudioManagerBase* manager, const AudioParameters& params)
      : manager_(manager), params_(params) {}

  OpenOutcome Open() override {
    if (!params_.IsValid() || params_.sample_rate() != 48000)
      return OpenOutcome::kFailed;
    sockaddr_un endpoint = {AF_UNIX, "/run/audio/0"};
    socket_.reset(socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0));
    static constexpr char kHello[] = "SAU1 record\n";
    if (!socket_.is_valid() ||
        connect(socket_.get(), reinterpret_cast<sockaddr*>(&endpoint),
                sizeof(endpoint)) < 0 ||
        send(socket_.get(), kHello, sizeof(kHello) - 1, MSG_NOSIGNAL) !=
            sizeof(kHello) - 1)
      return OpenOutcome::kFailed;
    std::string answer;
    while (!answer.ends_with('\n')) {
      pollfd wait = {socket_.get(), POLLIN, 0};
      char byte;
      if (answer.size() > 100 || poll(&wait, 1, 2000) <= 0 ||
          recv(socket_.get(), &byte, 1, MSG_DONTWAIT) != 1)
        return OpenOutcome::kFailed;
      answer += byte;
    }
    if (answer != "ok\n") {
      return answer.find("allowed") != std::string::npos
                 ? OpenOutcome::kFailedSystemPermissions
             : answer.find("another") != std::string::npos
                 ? OpenOutcome::kFailedInUse
                 : OpenOutcome::kFailed;
    }
    bus_ = AudioBus::Create(params_);
    return OpenOutcome::kSuccess;
  }
  void Start(AudioInputCallback* callback) override {
    callback_ = callback;
    timer_.Start(FROM_HERE, params_.GetBufferDuration() / 2, this,
                 &SefarInput::Listen);
  }
  void Stop() override {
    timer_.Stop();
    callback_ = nullptr;
  }
  void Close() override {
    Stop();
    socket_.reset();
    manager_->ReleaseInputStream(this);
  }
  double GetMaxVolume() override { return 1; }
  void SetVolume(double) override {}
  double GetVolume() override { return 1; }
  bool SetAutomaticGainControl(bool) override { return false; }
  bool GetAutomaticGainControl() override { return false; }
  bool IsMuted() override { return false; }
  void SetOutputDeviceForAec(const std::string&) override {}

 private:
  void Listen() {
    while (true) {
      uint8_t chunk[4096];
      ssize_t count = recv(socket_.get(), chunk, sizeof(chunk), MSG_DONTWAIT);
      if (count < 0 && errno == EINTR)
        continue;
      if (count < 0 && (errno == EAGAIN || errno == EWOULDBLOCK))
        break;
      if (count <= 0) {  // The service or the person ended it.
        timer_.Stop();
        callback_->OnError(AudioInputCallback::Error::kRuntimeError);
        return;
      }
      auto bytes = base::span(chunk).first(static_cast<size_t>(count));
      heard_.insert(heard_.end(), bytes.begin(), bytes.end());
    }
    const size_t frames = bus_->frames();
    size_t at = 0;
    for (; heard_.size() - at >= frames * 2; at += frames * 2) {
      for (int c = 0; c < bus_->channels(); ++c) {
        auto out = bus_->channel(c);
        for (size_t i = 0; i < frames; ++i) {
          const int16_t sample = static_cast<int16_t>(
              heard_[at + i * 2] | heard_[at + i * 2 + 1] << 8);
          out[i] = sample / 32768.f;
        }
      }
      const int64_t waiting = (heard_.size() - at) / 2;
      callback_->OnData(bus_.get(),
                        base::TimeTicks::Now() -
                            base::Microseconds(waiting * 1000000 / 48000),
                        1, {});
    }
    heard_.erase(heard_.begin(), heard_.begin() + at);
  }

  const raw_ptr<AudioManagerBase> manager_;
  const AudioParameters params_;
  raw_ptr<AudioInputCallback> callback_ = nullptr;
  std::unique_ptr<AudioBus> bus_;
  std::vector<uint8_t> heard_;
  base::ScopedFD socket_;
  base::RepeatingTimer timer_;
};

class SefarAudioManager final : public AudioManagerBase {
 public:
  SefarAudioManager(std::unique_ptr<AudioThread> thread, AudioLogFactory* log)
      : AudioManagerBase(std::move(thread), log) {}
  const std::string_view GetName() override { return "Sefar"; }
  bool HasAudioOutputDevices() override { return true; }
  // The kernel's MIC call, 1: is there an input?
  bool HasAudioInputDevices() override { return syscall(89, 1L) == 1; }
  bool GetAudioInputDeviceNames(AudioDeviceNames* devices) override {
    if (HasAudioInputDevices())
      devices->push_front(AudioDeviceName::CreateDefault());
    return true;
  }
  AudioParameters GetInputStreamParameters(const std::string&) override {
    return AudioParameters(AudioParameters::AUDIO_PCM_LOW_LATENCY,
                           ChannelLayoutConfig::Mono(), 48000, 480);
  }
  bool GetAudioOutputDeviceNames(AudioDeviceNames* devices) override {
    devices->push_front(AudioDeviceName::CreateDefault());
    return true;
  }

  AudioOutputStream* MakeLinearOutputStream(
      const AudioParameters& params, const LogCallback&) override {
    return new SefarOutput(this, params);
  }
  AudioOutputStream* MakeLowLatencyOutputStream(
      const AudioParameters& params, const std::string&,
      const LogCallback& log) override {
    return MakeLinearOutputStream(params, log);
  }
  AudioParameters GetPreferredOutputStreamParameters(
      const std::string&, const AudioParameters&) override {
    return AudioParameters(AudioParameters::AUDIO_PCM_LOW_LATENCY,
                           ChannelLayoutConfig::Stereo(), 48000, 480);
  }
  AudioInputStream* MakeLinearInputStream(
      const AudioParameters& params, const std::string&,
      const LogCallback&) override {
    return new SefarInput(this, params);
  }
  AudioInputStream* MakeLowLatencyInputStream(
      const AudioParameters& params, const std::string&,
      const LogCallback&) override {
    return new SefarInput(this, params);
  }
};

}  // namespace

std::unique_ptr<AudioManager> CreateAudioManager(
    std::unique_ptr<AudioThread> thread, AudioLogFactory* log) {
  if (base::CommandLine::ForCurrentProcess()->HasSwitch(
          switches::kDisableAudioOutput))
    return std::make_unique<FakeAudioManager>(std::move(thread), log);
  return std::make_unique<SefarAudioManager>(std::move(thread), log);
}

}  // namespace media
