// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#include "sefar_ozone.h"

#include <poll.h>
#include <unistd.h>
#include <algorithm>
#include <map>
#include <memory>
#include <optional>
#include <tuple>
#include <utility>
#include "base/files/scoped_file.h"
#include "base/functional/bind.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/ref_counted_memory.h"
#include "base/no_destructor.h"
#include "base/synchronization/lock.h"
#include "base/task/thread_pool.h"
#include "base/timer/timer.h"
#include "base/strings/utf_string_conversions.h"
#include "sefar_appearance.h"
#include "sefar_desktop.h"
#include "sefar_display.h"
#include "sefar_frames.h"
#include "third_party/skia/include/core/SkImage.h"
#include "third_party/skia/include/core/SkSurface.h"
#include "ui/events/event.h"
#include "ui/events/keycodes/dom/dom_code.h"
#include "ui/events/keycodes/dom/dom_key.h"
#include "ui/events/keycodes/keyboard_code_conversion.h"
#include "ui/gfx/vsync_provider.h"
#include "ui/ozone/common/egl_util.h"
#include "ui/ozone/common/gl_ozone_egl.h"
#include "ui/ozone/common/gl_surface_egl_readback.h"
#include "ui/ozone/public/gpu_platform_support_host.h"
#include "ui/ozone/public/platform_clipboard.h"
#include "ui/ozone/public/surface_ozone_canvas.h"
#include "ui/platform_window/platform_window_delegate.h"

namespace ui::sefar {
namespace {
// The Viz compositor can run on a separate thread. The UI thread owns the
// socket, mappings and input dispatch. Only immutable Skia snapshots cross.
struct Frame {
  sk_sp<SkImage> image;
  gfx::Rect damage;
  gfx::Size extent;
};
struct Mailbox {
  Frame pending;
  // Only crop relative to a matching, committed shared-memory image.
  gfx::Size committed;
};
struct Mailboxes {
  base::Lock lock;
  std::map<gfx::AcceleratedWidget, Mailbox> frames GUARDED_BY(lock);
};
Mailboxes& Boxes() {
  static base::NoDestructor<Mailboxes> boxes;
  return *boxes;
}

// A picture from the process that draws apart. False: no such window.
bool TakeFrame(gfx::AcceleratedWidget widget, const SkPixmap& picture,
               const gfx::Rect& damage) {
  auto& boxes = Boxes();
  base::AutoLock lock(boxes.lock);
  auto it = boxes.frames.find(widget);
  if (it == boxes.frames.end())
    return false;
  const gfx::Rect full(picture.width(), picture.height());
  auto& frame = it->second.pending;
  gfx::Rect dirty = damage;
  if (it->second.committed != full.size() ||
      (frame.image && frame.extent != full.size())) {
    dirty = full;
  } else {
    dirty.Union(frame.damage);
  }
  // The other process writes there again after this: keep a copy.
  SkPixmap part;
  sk_sp<SkImage> image;
  if (picture.extractSubset(&part, SkIRect::MakeXYWH(dirty.x(), dirty.y(),
                                                     dirty.width(),
                                                     dirty.height()))) {
    image = SkImages::RasterFromPixmapCopy(part);
  }
  if (image)
    frame = Frame{std::move(image), dirty, full.size()};
  return true;
}

class Canvas final : public SurfaceOzoneCanvas {
 public:
  explicit Canvas(gfx::AcceleratedWidget widget) : widget_(widget) {}
  void ResizeCanvas(const gfx::Size& size, float scale) override {
    // Repeated configure events can retain the same pixel extent.
    if (surface_ && surface_->width() == size.width() &&
        surface_->height() == size.height())
      return;
    reset_ = true;
    surface_ = SkSurfaces::Raster(
        SkImageInfo::MakeN32Premul(size.width(), size.height()));
  }
  SkCanvas* GetCanvas() override {
    return surface_ ? surface_->getCanvas() : nullptr;
  }
  void PresentCanvas(const gfx::Rect& damage) override {
    if (!surface_)
      return;
    // A present with no intervening draw reuses Skia's generation.
    // Preserve a pending mailbox entry, including its accumulated damage.
    const auto generation = surface_->generationID();
    if (!reset_ && generation == last_generation_)
      return;
    auto& boxes = Boxes();
    base::AutoLock lock(boxes.lock);
    auto it = boxes.frames.find(widget_);
    if (it == boxes.frames.end())
      return;
    const gfx::Rect full(surface_->width(), surface_->height());
    auto& frame = it->second.pending;
    gfx::Rect dirty = damage;
    if (reset_ || it->second.committed != full.size() ||
        (frame.image && frame.extent != full.size()) ||
        damage.IsEmpty() || !full.Contains(damage)) {
      dirty = full;
    } else {
      dirty.Union(frame.damage);
    }
    // Retaining an immutable snapshot of the entire raster surface can
    // force Skia to copy every row on the next draw. For small changes,
    // freeze just the accumulated region from the newest surface.
    sk_sp<SkImage> image;
    if (int64_t{dirty.width()} * dirty.height() * 4 <=
        int64_t{full.width()} * full.height()) {
      image = surface_->makeImageSnapshot(SkIRect::MakeXYWH(
          dirty.x(), dirty.y(), dirty.width(), dirty.height()));
    }
    if (!image)
      image = surface_->makeImageSnapshot();
    if (!image) {
      reset_ = true;
      return;
    }
    frame.damage = dirty;
    frame.extent = full.size();
    last_generation_ = generation;
    reset_ = false;
    frame.image = std::move(image);
  }
  std::unique_ptr<gfx::VSyncProvider> CreateVSyncProvider() override {
    return nullptr;
  }

 private:
  const gfx::AcceleratedWidget widget_;
  sk_sp<SkSurface> surface_;
  uint32_t last_generation_ = 0;
  bool reset_ = true;
};

// The stock headless EGL surface discards swaps when no PNG directory
// is configured. Deliver BGRA pixels to the same UI-thread mailbox as
// raster Viz. GLSurfaceEglReadback owns and reuses its buffer, so keep
// an immutable copy until the display server releases the last frame.
class ViewEGL final : public GLSurfaceEglReadback {
 public:
  ViewEGL(gl::GLDisplayEGL* display, gfx::AcceleratedWidget widget)
      : GLSurfaceEglReadback(display), widget_(widget) {}

  bool Resize(const gfx::Size& size, float scale, const gfx::ColorSpace& space,
              bool alpha) override {
    if (size.IsEmpty() || size.width() > 8192 || size.height() > 8192)
      return false;
    return GLSurfaceEglReadback::Resize(size, scale, space, alpha);
  }

 private:
  ~ViewEGL() override = default;

  bool HandlePixels(uint8_t* pixels) override {
    const auto size = GetSize();
    if (!pixels || size.IsEmpty())
      return false;
    const auto info = SkImageInfo::Make(size.width(), size.height(),
                                        kBGRA_8888_SkColorType,
                                        kPremul_SkAlphaType);
    auto image = SkImages::RasterFromPixmapCopy(
        SkPixmap(info, pixels, info.minRowBytes()));
    if (!image)
      return false;
    auto& boxes = Boxes();
    base::AutoLock lock(boxes.lock);
    auto it = boxes.frames.find(widget_);
    if (it == boxes.frames.end())
      return false;
    it->second.pending = Frame{std::move(image), gfx::Rect(size), size};
    return true;
  }

  const gfx::AcceleratedWidget widget_;
};

class SefarEGL final : public GLOzoneEGL {
 public:
  scoped_refptr<gl::GLSurface> CreateViewGLSurface(
      gl::GLDisplay* display, gfx::AcceleratedWidget widget) override {
    return gl::InitializeGLSurface(base::MakeRefCounted<ViewEGL>(
        display->GetAs<gl::GLDisplayEGL>(), widget));
  }

  scoped_refptr<gl::GLSurface> CreateOffscreenGLSurface(
      gl::GLDisplay* display, const gfx::Size& size) override {
    return gl::InitializeGLSurface(base::MakeRefCounted<gl::PbufferGLSurfaceEGL>(
        display->GetAs<gl::GLDisplayEGL>(), size));
  }

 protected:
  gl::EGLDisplayPlatform GetNativeDisplay() override {
    return gl::EGLDisplayPlatform(EGL_DEFAULT_DISPLAY);
  }

  bool LoadGLES2Bindings(const gl::GLImplementationParts& impl) override {
    return LoadDefaultEGLGLES2Bindings(impl);
  }
};

class Factory final : public HeadlessSurfaceFactory {
 public:
  Factory() : HeadlessSurfaceFactory(base::FilePath()) {}
  std::vector<gl::GLImplementationParts> GetAllowedGLImplementations() override {
    return {gl::GLImplementationParts(gl::kGLImplementationEGLGLES2),
            gl::GLImplementationParts(gl::kGLImplementationEGLANGLE)};
  }
  GLOzone* GetGLOzone(const gl::GLImplementationParts& impl) override {
    if (impl.gl == gl::kGLImplementationEGLGLES2 ||
        impl.gl == gl::kGLImplementationEGLANGLE)
      return &egl_;
    return nullptr;
  }
  std::unique_ptr<SurfaceOzoneCanvas> CreateCanvasForWidget(
      gfx::AcceleratedWidget widget) override {
    if (DrawsApart())
      return MakeFarCanvas(widget);
    return std::make_unique<Canvas>(widget);
  }

 private:
  SefarEGL egl_;
};

DomCode ToCode(int scan) {
  struct Entry {
    int scan;
    DomCode code;
  };
#define DOM_CODE(usb, evdev, xkb, win, mac, code, id) {evdev, DomCode::id}
#define DOM_CODE_DECLARATION static constexpr Entry keys[] =
#include "ui/events/keycodes/dom/dom_code_data.inc"
#undef DOM_CODE
#undef DOM_CODE_DECLARATION
  for (const auto& entry : keys) {
    if (scan > 0 && entry.scan == scan)
      return entry.code;
  }
  return DomCode::NONE;
}

// The clipboard of the desktop. It takes text only: pictures and formatted
// text that a page copies stay inside the browser (ClipboardOzone keeps them
// while the browser is the one that copied last).
class Clipboard final : public PlatformClipboard {
 public:
  // The window whose connection is used; one at a time.
  void Use(Display* display) { display_ = display; }
  void Drop(Display* display) {
    if (display_ != display)
      return;
    display_ = nullptr;
    there_ = false;
  }
  void Offered(bool text) {
    there_ = text;
    if (!owner_ && changed_)
      changed_.Run(ClipboardBuffer::kCopyPaste);
  }
  void Cancelled() {
    owner_ = false;
    text_ = nullptr;
  }
  void Send(int fd) {
    base::ScopedFD to(fd);
    if (text_)
      base::ThreadPool::PostTask(FROM_HERE, {base::MayBlock()},
                                 base::BindOnce(&Write, std::move(to), text_));
  }

  void OfferClipboardData(ClipboardBuffer buffer, const DataMap& data) override {
    if (buffer != ClipboardBuffer::kCopyPaste)
      return;
    text_ = nullptr;
    for (const char* kind : {kUtf8, "text/plain", "UTF8_STRING"}) {
      if (auto found = data.find(kind); found != data.end()) {
        text_ = found->second;
        break;
      }
    }
    owner_ = true;
    // Without text the desktop's clipboard keeps what it had.
    if (display_ && text_)
      display_->Copy();
  }
  void RequestClipboardData(ClipboardBuffer buffer,
                            const std::string& kind,
                            RequestDataClosure done) override {
    int pipes[2];
    if (buffer != ClipboardBuffer::kCopyPaste || !there_ || !display_ ||
        !(kind == kUtf8 || kind == "text/plain" || kind == "UTF8_STRING") ||
        pipe(pipes)) {
      std::move(done).Run(nullptr);
      return;
    }
    base::ScopedFD from(pipes[0]);
    if (!display_->Paste(pipes[1])) {
      std::move(done).Run(nullptr);
      return;
    }
    base::ThreadPool::PostTaskAndReplyWithResult(
        FROM_HERE, {base::MayBlock(), base::TaskPriority::USER_BLOCKING},
        base::BindOnce(&Read, std::move(from)), std::move(done));
  }
  void GetAvailableMimeTypes(ClipboardBuffer buffer,
                             GetMimeTypesClosure done) override {
    std::vector<std::string> kinds;
    if (buffer == ClipboardBuffer::kCopyPaste && there_)
      kinds = {kUtf8, "text/plain"};
    std::move(done).Run(kinds);
  }
  void IsSelectionOwner(ClipboardBuffer buffer,
                        IsSelectionOwnerClosure done) override {
    std::move(done).Run(buffer == ClipboardBuffer::kCopyPaste && owner_);
  }
  void SetClipboardDataChangedCallback(
      ClipboardDataChangedCallback changed) override {
    changed_ = std::move(changed);
  }
  bool IsSelectionBufferAvailable() const override { return false; }

 private:
  static constexpr char kUtf8[] = "text/plain;charset=utf-8";
  // The desktop holds one megabyte at most.
  static constexpr size_t kMost = 1 << 20;

  static void Write(base::ScopedFD to, Data text) {
    base::span<const uint8_t> rest = *text;
    while (!rest.empty()) {
      const ssize_t n = write(to.get(), rest.data(), rest.size());
      if (n < 0 && errno == EINTR)
        continue;
      if (n <= 0)
        return;
      rest = rest.subspan(static_cast<size_t>(n));
    }
  }
  static Data Read(base::ScopedFD from) {
    std::vector<uint8_t> text;
    std::array<uint8_t, 16384> part;
    while (text.size() <= kMost) {
      pollfd wait{from.get(), POLLIN, 0};
      if (poll(&wait, 1, 3000) <= 0)
        return nullptr;
      const ssize_t n = read(from.get(), part.data(), part.size());
      if (n < 0 && errno == EINTR)
        continue;
      if (n < 0)
        return nullptr;
      if (n == 0)
        return base::MakeRefCounted<base::RefCountedBytes>(std::move(text));
      const auto got = base::span(part).first(static_cast<size_t>(n));
      text.insert(text.end(), got.begin(), got.end());
    }
    return nullptr;
  }

  raw_ptr<Display> display_ = nullptr;
  // The desktop has text; the browser copied last.
  bool there_ = false;
  bool owner_ = false;
  Data text_;
  ClipboardDataChangedCallback changed_;
};
Clipboard& Board() {
  static base::NoDestructor<Clipboard> board;
  return *board;
}

class Window final : public HeadlessWindow {
 public:
  Window(PlatformWindowDelegate* delegate,
         HeadlessWindowManager* manager,
         const gfx::Rect& bounds)
      : HeadlessWindow(delegate, manager, bounds) {
    auto& boxes = Boxes();
    base::AutoLock lock(boxes.lock);
    boxes.frames.try_emplace(widget());
  }
  ~Window() override {
    Board().Drop(display_.get());
    auto& boxes = Boxes();
    base::AutoLock lock(boxes.lock);
    boxes.frames.erase(widget());
  }
  void SetTitle(const std::u16string& title) override {
    title_ = base::UTF16ToUTF8(title);
    if (display_)
      display_->SetTitle(title_);
  }
  void Show(bool inactive) override {
    HeadlessWindow::Show(inactive);
    if (!display_) {
      shown_ = false;
      display_ = std::make_unique<Display>();
      display_->SetTitle(title_);
      connected_ = display_->Open();
      Board().Use(display_.get());
      deadline_ = base::TimeTicks::Now() + base::Seconds(5);
      timer_.Start(FROM_HERE, base::Milliseconds(16), this, &Window::Pump);
    }
  }
  void Hide() override {
    timer_.Stop();
    Board().Drop(display_.get());
    display_.reset();
    {
      auto& boxes = Boxes();
      base::AutoLock lock(boxes.lock);
      boxes.frames.at(widget()) = Mailbox{};
    }
    requested_size_.reset();
    buttons_ = modifiers_ = 0;
    HeadlessWindow::Hide();
  }

 // The desktop answers with an event and a new size.
  void SetFullscreen(bool on, int64_t) override {
    if (display_)
      display_->SetFullscreen(on);
  }

 private:
  void Pump() {
    std::vector<Event> events;
    if (!connected_ || !display_->Pump(events) ||
        (!shown_ && !display_->Ready() && base::TimeTicks::Now() > deadline_)) {
      Error();
      return;
    }
    auto weak = GetWeakPtr();
    for (auto event : events) {
      Dispatch(event);
      if (!weak || !display_ || event.kind == Event::kClose)
        return;
    }
    if (!display_->Ready())
      return;
    if (!shown_)
      VLOG(1) << "Sefar Display ready";
    shown_ = true;
    Frame frame;
    {
      auto& boxes = Boxes();
      base::AutoLock lock(boxes.lock);
      frame = std::exchange(boxes.frames.at(widget()).pending, Frame{});
    }
    const auto& image = frame.image;
    if (!image)
      return;
    const int w = frame.extent.width(), h = frame.extent.height();
    // Viz can still have a frame from before the last configure. Never
    // commit that old size after acknowledging the desktop's new bounds.
    if (requested_size_ && *requested_size_ != gfx::Size(w, h))
      return;
    gfx::Rect rect(w, h);
    if (display_->HasFrame(w, h) && !frame.damage.IsEmpty() &&
        rect.Contains(frame.damage))
      rect = frame.damage;
    const bool cropped = image->width() != w || image->height() != h;
    if (cropped && (rect.width() != image->width() || rect.height() != image->height())) {
      Error();
      return;
    }
    auto* dst = static_cast<uint32_t*>(display_->Begin(w, h));
    if (!dst ||
        !image->readPixels(nullptr, SkImageInfo::MakeN32Premul(
                                       rect.width(), rect.height()),
                           dst + rect.y() * w + rect.x(), 4 * w,
                           cropped ? 0 : rect.x(), cropped ? 0 : rect.y()) ||
        !display_->Commit(rect.x(), rect.y(), rect.width(), rect.height())) {
      Error();
      return;
    }
    auto& boxes = Boxes();
    base::AutoLock lock(boxes.lock);
    boxes.frames.at(widget()).committed = frame.extent;
  }
  void Error() {
    LOG(ERROR) << "Sefar Display connection or frame submission failed";
    timer_.Stop();
    delegate()->OnCloseRequest();
  }
  void Dispatch(const Event& e) {
    switch (e.kind) {
      case Event::kAppearance:
        AppearanceChanges().Notify(e.a != 0, e.b);
        break;
      case Event::kFull:
        FullscreenChanges().Notify(e.a != 0);
        break;
      case Event::kOffer:
        Board().Offered(e.a != 0);
        break;
      case Event::kSend:
        Board().Send(e.a);
        break;
      case Event::kCancelled:
        Board().Cancelled();
        break;
      case Event::kResize: {
        requested_size_ = gfx::Size(e.a, e.b);
        gfx::Rect bounds = GetBoundsInPixels();
        if (bounds.size() == gfx::Size(e.a, e.b))
          break;
        bounds.set_size(gfx::Size(e.a, e.b));
        SetBoundsInPixels(bounds);
        break;
      }
      case Event::kFocus:
        if (e.a) {
          Activate();
        } else {
          modifiers_ = buttons_ = 0;
          Deactivate();
        }
        break;
      case Event::kClose:
        timer_.Stop();
        delegate()->OnCloseRequest();
        break;
      case Event::kMove:
        at_ = gfx::PointF(e.a, e.b);
        Mouse(buttons_ ? EventType::kMouseDragged : EventType::kMouseMoved, 0);
        break;
      case Event::kLeave:
        Mouse(EventType::kMouseExited, 0);
        break;
      case Event::kWheel: {
        MouseWheelEvent event(gfx::Vector2d(0, e.a), at_, at_,
                              base::TimeTicks::Now(), modifiers_ | buttons_, 0);
        delegate()->DispatchEvent(&event);
        break;
      }
      case Event::kButton: {
        int flag = e.a == 0x110   ? EF_LEFT_MOUSE_BUTTON
                   : e.a == 0x111 ? EF_RIGHT_MOUSE_BUTTON
                   : e.a == 0x112 ? EF_MIDDLE_MOUSE_BUTTON
                                  : 0;
        if (!flag)
          break;
        buttons_ = e.b ? buttons_ | flag : buttons_ & ~flag;
        Mouse(e.b ? EventType::kMousePressed : EventType::kMouseReleased, flag);
        break;
      }
      case Event::kMods:
        modifiers_ = ((e.a & 1) ? EF_SHIFT_DOWN : 0) |
                     ((e.a & 4) ? EF_CONTROL_DOWN : 0) |
                     ((e.a & 8) ? EF_ALT_DOWN : 0);
        break;
      case Event::kText: {
        // The key keeps its US name for pages that read shortcuts from it,
        // as other systems do for an Arabic keyboard.
        const DomCode code = ToCode(e.b);
        const DomKey key = DomKey::FromCharacter(e.a);
        DomKey us;
        KeyboardCode symbol = VKEY_UNKNOWN;
        if (code != DomCode::NONE)
          std::ignore = DomCodeToUsLayoutDomKey(code, 0, &us, &symbol);
        auto weak = GetWeakPtr();
        KeyEvent press(EventType::kKeyPressed, symbol, code, EF_IS_SYNTHESIZED,
                       key, base::TimeTicks::Now());
        delegate()->DispatchEvent(&press);
        if (!weak)
          break;
        auto character = KeyEvent::FromCharacter(
            static_cast<char16_t>(e.a), symbol, code, EF_IS_SYNTHESIZED,
            base::TimeTicks::Now());
        delegate()->DispatchEvent(&character);
        if (!weak)
          break;
        KeyEvent release(EventType::kKeyReleased, symbol, code,
                         EF_IS_SYNTHESIZED, key, base::TimeTicks::Now());
        delegate()->DispatchEvent(&release);
        break;
      }
      case Event::kKey: {
        DomCode code = ToCode(e.a);
        DomKey key;
        KeyboardCode symbol;
        if (code != DomCode::NONE &&
            DomCodeToUsLayoutDomKey(code, modifiers_, &key, &symbol)) {
          KeyEvent event(e.b ? EventType::kKeyPressed : EventType::kKeyReleased,
                         symbol, code, modifiers_ | EF_IS_SYNTHESIZED, key,
                         base::TimeTicks::Now());
          // Sefar Display supplies physical keys only. Bypass the host IME
          // for this translated pair so it cannot insert a duplicate char.
          delegate()->DispatchEvent(&event);
          if (e.b && !(modifiers_ & (EF_CONTROL_DOWN | EF_ALT_DOWN)) &&
              (key.IsCharacter() || symbol == VKEY_RETURN)) {
            auto character = KeyEvent::FromCharacter(
                symbol == VKEY_RETURN ? u'\r' : key.ToCharacter(), symbol, code,
                modifiers_ | EF_IS_SYNTHESIZED, base::TimeTicks::Now());
            delegate()->DispatchEvent(&character);
          }
        }
        break;
      }
    }
  }
  void Mouse(EventType type, int changed) {
    MouseEvent event(type, at_, at_, base::TimeTicks::Now(),
                     buttons_ | modifiers_ | changed, changed);
    // Two quick presses at one place are a double click.
    if (type == EventType::kMousePressed) {
      clicks_ = last_press_ &&
                        MouseEvent::IsRepeatedClickEvent(*last_press_, event)
                    ? std::min(clicks_ + 1, 3)
                    : 1;
      last_press_ = std::make_unique<MouseEvent>(event);
      event.SetClickCount(clicks_);
    } else if (type == EventType::kMouseReleased) {
      event.SetClickCount(
          last_press_ && last_press_->changed_button_flags() == changed
              ? clicks_
              : 1);
    }
    delegate()->DispatchEvent(&event);
  }
  std::optional<gfx::Size> requested_size_;
  gfx::PointF at_;
  int buttons_ = 0;
  int modifiers_ = 0;
  std::unique_ptr<MouseEvent> last_press_;
  int clicks_ = 1;
  std::string title_ = "Sefar Browser";
  bool connected_ = false;
  bool shown_ = false;
  base::TimeTicks deadline_;
  std::unique_ptr<Display> display_;
  base::RepeatingTimer timer_;
};
}  // namespace

PlatformClipboard* GetClipboard() {
  return &Board();
}
std::unique_ptr<PlatformWindow> MakeWindow(PlatformWindowDelegate* delegate,
                                           HeadlessWindowManager* manager,
                                           const gfx::Rect& bounds) {
  return std::make_unique<Window>(delegate, manager, bounds);
}
std::unique_ptr<HeadlessSurfaceFactory> MakeFactory() {
  return std::make_unique<Factory>();
}
std::unique_ptr<GpuPlatformSupportHost> MakeGpuHost() {
  return MakeFrameHost(base::BindRepeating(&TakeFrame));
}
}  // namespace ui::sefar
