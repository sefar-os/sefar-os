// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#ifndef UI_OZONE_PLATFORM_SEFAR_SEFAR_FRAMES_H_
#define UI_OZONE_PLATFORM_SEFAR_SEFAR_FRAMES_H_
#include <memory>
#include <string>
#include "base/functional/callback.h"
#include "mojo/public/cpp/bindings/binder_map.h"
#include "third_party/skia/include/core/SkPixmap.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/size.h"
#include "ui/gfx/native_ui_types.h"
#include "ui/ozone/public/gpu_platform_support_host.h"
#include "ui/ozone/public/surface_ozone_canvas.h"

// Pictures of windows when a process of its own draws (docs/webgl-card-plan.md,
// step D-5).
namespace ui::sefar {
// Whether this is that process.
bool DrawsApart();
// There: a surface whose pictures go to the browser.
std::unique_ptr<SurfaceOzoneCanvas> MakeFarCanvas(gfx::AcceleratedWidget widget);
void AddFrameSource(mojo::BinderMap* binders);
// In the browser: `deliver` gets the whole picture and what changed in it,
// copies what it wants to keep, and says whether that window still is. On
// the UI thread.
using Deliver = base::RepeatingCallback<
    bool(gfx::AcceleratedWidget, const SkPixmap&, const gfx::Rect&)>;
std::unique_ptr<GpuPlatformSupportHost> MakeFrameHost(Deliver deliver);
// Also there, on the same thread: what the process that draws says of the
// graphics card, as text. Whatever draws may be a page's: it is only text.
void AskMeter(base::OnceCallback<void(const std::string&)> done);
}  // namespace ui::sefar
#endif
