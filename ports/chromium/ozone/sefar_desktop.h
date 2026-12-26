// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// What the desktop gives the browser besides a surface. UI thread only.
#ifndef UI_OZONE_PLATFORM_SEFAR_SEFAR_DESKTOP_H_
#define UI_OZONE_PLATFORM_SEFAR_SEFAR_DESKTOP_H_

#include "base/callback_list.h"
#include "base/no_destructor.h"

namespace ui::sefar {
// The desktop gave the window the whole screen (true) or took it back, also
// without being asked: the person can end it from the top bar.
inline auto& FullscreenChanges() {
  static base::NoDestructor<base::RepeatingCallbackList<void(bool)>> list;
  return *list;
}
}  // namespace ui::sefar
#endif
