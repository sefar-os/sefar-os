// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#include "sefar_frames.h"

#include <map>
#include <string>
#include <utility>
#include "base/command_line.h"
#include "base/functional/bind.h"
#include "base/logging.h"
#include "base/memory/unsafe_shared_memory_region.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/synchronization/lock.h"
#include "base/task/sequenced_task_runner.h"
#include "mojo/public/cpp/bindings/receiver.h"
#include "mojo/public/cpp/bindings/remote.h"
#include "mojo/public/cpp/bindings/self_owned_receiver.h"
#include "mojo/public/cpp/bindings/shared_remote.h"
#include "third_party/skia/include/core/SkCanvas.h"
#include "third_party/skia/include/core/SkImageInfo.h"
#include "third_party/skia/include/core/SkSurface.h"
#include "ui/gfx/vsync_provider.h"
#include "ui/ozone/platform/sefar/mojom/sefar_frames.mojom.h"

// The Vulkan layer of Sefar (crates/sefar-vk). Not in every program that has
// this file.
extern "C" __attribute__((weak)) size_t sefar_vk_meter(char* to, size_t room);

namespace ui::sefar {
namespace {
constexpr int kMostSide = 8192;
constexpr size_t kMostMeter = 8192;

std::string Meter() {
  if (!sefar_vk_meter)
    return std::string();
  std::string lines(kMostMeter, '\0');
  lines.resize(sefar_vk_meter(lines.data(), lines.size()));
  return lines;
}

SkImageInfo Info(const gfx::Size& size) {
  return SkImageInfo::MakeN32Premul(size.width(), size.height());
}
size_t Bytes(const gfx::Size& size) {
  return size_t{4} * size.width() * size.height();
}
bool Fits(const gfx::Size& size) {
  return !size.IsEmpty() && size.width() <= kMostSide &&
         size.height() <= kMostSide;
}

// The way to the browser, once it has said where. Surfaces live on the
// compositor's thread, the browser's word comes on the main one.
struct Way {
  base::Lock lock;
  mojo::SharedRemote<mojom::FrameHost> host GUARDED_BY(lock);
};
Way& TheWay() {
  static base::NoDestructor<Way> way;
  return *way;
}

class Source final : public mojom::FrameSource {
 public:
  void Start(mojo::PendingRemote<mojom::FrameHost> host) override {
    auto& way = TheWay();
    base::AutoLock lock(way.lock);
    way.host = mojo::SharedRemote<mojom::FrameHost>(std::move(host));
  }
  void Meter(MeterCallback done) override {
    std::move(done).Run(sefar::Meter());
  }
};

// In the browser, on its UI thread: the way to the process that draws.
mojo::Remote<mojom::FrameSource>& TheSource() {
  static base::NoDestructor<mojo::Remote<mojom::FrameSource>> source;
  return *source;
}

class FarCanvas final : public SurfaceOzoneCanvas {
 public:
  explicit FarCanvas(gfx::AcceleratedWidget widget) : widget_(widget) {}
  void ResizeCanvas(const gfx::Size& size, float scale) override {
    if (surface_ && size == size_)
      return;
    size_ = size;
    surface_ = Fits(size) ? SkSurfaces::Raster(Info(size)) : nullptr;
    memory_ = {};
    mapping_ = {};
    dirty_ = gfx::Rect();
    all_ = true;
  }
  SkCanvas* GetCanvas() override {
    return surface_ ? surface_->getCanvas() : nullptr;
  }
  void PresentCanvas(const gfx::Rect& damage) override {
    if (!surface_)
      return;
    const gfx::Rect full(size_);
    if (all_ || damage.IsEmpty() || !full.Contains(damage))
      dirty_ = full;
    else
      dirty_.Union(damage);
    all_ = false;
    Send();
  }
  std::unique_ptr<gfx::VSyncProvider> CreateVSyncProvider() override {
    return nullptr;
  }

 private:
  // One picture on its way at a time. What changes meanwhile goes together
  // in the next one.
  void Send() {
    if (sent_ || dirty_.IsEmpty() || !surface_)
      return;
    mojo::SharedRemote<mojom::FrameHost> host;
    {
      auto& way = TheWay();
      base::AutoLock lock(way.lock);
      host = way.host;
    }
    if (!host) {
      // The browser speaks first, by another way than the one that made
      // this surface.
      Later();
      return;
    }
    base::UnsafeSharedMemoryRegion given;
    if (!mapping_.IsValid()) {
      memory_ = base::UnsafeSharedMemoryRegion::Create(Bytes(size_));
      mapping_ = memory_.Map();
      if (!mapping_.IsValid()) {
        LOG(ERROR) << "Sefar: no memory for a window's picture";
        Later();
        return;
      }
      given = memory_.Duplicate();
      dirty_ = gfx::Rect(size_);
    }
    const SkPixmap to(Info(size_), mapping_.data(), Info(size_).minRowBytes());
    SkPixmap part;
    if (!to.extractSubset(&part, SkIRect::MakeXYWH(dirty_.x(), dirty_.y(),
                                                   dirty_.width(),
                                                   dirty_.height())) ||
        !surface_->readPixels(part, dirty_.x(), dirty_.y())) {
      return;
    }
    sent_ = true;
    host->Present(widget_, size_, std::exchange(dirty_, gfx::Rect()),
                  std::move(given),
                  base::BindOnce(&FarCanvas::Shown, weak_.GetWeakPtr()));
  }
  void Shown() {
    sent_ = false;
    Send();
  }
  void Later() {
    base::SequencedTaskRunner::GetCurrentDefault()->PostDelayedTask(
        FROM_HERE, base::BindOnce(&FarCanvas::Send, weak_.GetWeakPtr()),
        base::Milliseconds(16));
  }

  const gfx::AcceleratedWidget widget_;
  gfx::Size size_;
  sk_sp<SkSurface> surface_;
  base::UnsafeSharedMemoryRegion memory_;
  base::WritableSharedMemoryMapping mapping_;
  gfx::Rect dirty_;
  bool all_ = true;
  bool sent_ = false;
  base::WeakPtrFactory<FarCanvas> weak_{this};
};

class Host final : public GpuPlatformSupportHost, public mojom::FrameHost {
 public:
  explicit Host(Deliver deliver) : deliver_(std::move(deliver)) {}

  void OnChannelDestroyed(int host_id) override {
    if (host_id != host_id_)
      return;
    receiver_.reset();
    windows_.clear();
    TheSource().reset();
  }
  void OnGpuServiceLaunched(int host_id, GpuHostBindInterfaceCallback binder,
                            GpuHostTerminateCallback) override {
    // In one process the surfaces hand their pictures over directly.
    if (base::CommandLine::ForCurrentProcess()->HasSwitch("in-process-gpu"))
      return;
    host_id_ = host_id;
    receiver_.reset();
    windows_.clear();
    auto& source = TheSource();
    source.reset();
    binder.Run(mojom::FrameSource::Name_,
               source.BindNewPipeAndPassReceiver().PassPipe());
    source->Start(receiver_.BindNewPipeAndPassRemote());
    LOG(INFO) << "Sefar: a process of its own draws";
  }

 private:
  struct Shared {
    gfx::Size size;
    base::WritableSharedMemoryMapping mapping;
  };
  void Present(uint64_t widget, const gfx::Size& size, const gfx::Rect& damage,
               base::UnsafeSharedMemoryRegion memory,
               PresentCallback done) override {
    if (!Fits(size) || damage.IsEmpty() || !gfx::Rect(size).Contains(damage)) {
      receiver_.ReportBadMessage("a picture that cannot be");
      return;
    }
    // A handful of windows at most are open at once.
    if (memory.IsValid() && (windows_.contains(widget) || windows_.size() < 64)) {
      auto mapping = memory.GetSize() >= Bytes(size)
                         ? memory.Map()
                         : base::WritableSharedMemoryMapping();
      windows_[widget] = Shared{size, std::move(mapping)};
    }
    auto it = windows_.find(widget);
    if (it != windows_.end() && it->second.size == size &&
        it->second.mapping.IsValid()) {
      const SkPixmap picture(Info(size), it->second.mapping.data(),
                             Info(size).minRowBytes());
      if (!deliver_.Run(static_cast<gfx::AcceleratedWidget>(widget), picture,
                        damage)) {
        windows_.erase(it);  // the window is gone
      }
    }
    std::move(done).Run();
  }

  const Deliver deliver_;
  int host_id_ = -1;
  mojo::Receiver<mojom::FrameHost> receiver_{this};
  std::map<uint64_t, Shared> windows_;
};
}  // namespace

bool DrawsApart() {
  static const bool apart =
      base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII("type") ==
      "gpu-process";
  return apart;
}
std::unique_ptr<SurfaceOzoneCanvas> MakeFarCanvas(gfx::AcceleratedWidget widget) {
  return std::make_unique<FarCanvas>(widget);
}
void AddFrameSource(mojo::BinderMap* binders) {
  if (!DrawsApart())
    return;
  binders->Add<mojom::FrameSource>(
      base::BindRepeating([](mojo::PendingReceiver<mojom::FrameSource> to) {
        mojo::MakeSelfOwnedReceiver(std::make_unique<Source>(), std::move(to));
      }),
      base::SequencedTaskRunner::GetCurrentDefault());
}
std::unique_ptr<GpuPlatformSupportHost> MakeFrameHost(Deliver deliver) {
  return std::make_unique<Host>(std::move(deliver));
}
void AskMeter(base::OnceCallback<void(const std::string&)> done) {
  if (base::CommandLine::ForCurrentProcess()->HasSwitch("in-process-gpu")) {
    std::move(done).Run(Meter());
  } else if (TheSource().is_bound() && TheSource().is_connected()) {
    TheSource()->Meter(base::BindOnce(
        [](base::OnceCallback<void(const std::string&)> done,
           const std::string& lines) {
          std::move(done).Run(lines.substr(0, kMostMeter));
        },
        std::move(done)));
  }
}
}  // namespace ui::sefar
