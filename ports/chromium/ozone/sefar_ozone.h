// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#ifndef UI_OZONE_PLATFORM_SEFAR_SEFAR_OZONE_H_
#define UI_OZONE_PLATFORM_SEFAR_SEFAR_OZONE_H_
#include <memory>
#include "ui/ozone/platform/headless/headless_surface_factory.h"
#include "ui/ozone/platform/headless/headless_window.h"

namespace ui {
class GpuPlatformSupportHost;
class PlatformClipboard;
}

namespace ui::sefar {
// The desktop's clipboard (text).
PlatformClipboard* GetClipboard();
std::unique_ptr<PlatformWindow> MakeWindow(PlatformWindowDelegate* delegate,
                                           HeadlessWindowManager* manager,
                                           const gfx::Rect& bounds);
std::unique_ptr<HeadlessSurfaceFactory> MakeFactory();
// Takes the pictures of a process that draws apart (sefar_frames.h).
std::unique_ptr<GpuPlatformSupportHost> MakeGpuHost();
}  // namespace ui::sefar
#endif
