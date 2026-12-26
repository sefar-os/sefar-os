// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#ifndef UI_OZONE_PLATFORM_SEFAR_SEFAR_APPEARANCE_H_
#define UI_OZONE_PLATFORM_SEFAR_SEFAR_APPEARANCE_H_

#include "base/callback_list.h"
#include "base/no_destructor.h"

namespace ui::sefar {
// UI thread only. Only the browser chrome subscribes, never page renderers.
inline auto& AppearanceChanges() {
  static base::NoDestructor<base::RepeatingCallbackList<void(bool, int)>> list;
  return *list;
}
}  // namespace ui::sefar
#endif
