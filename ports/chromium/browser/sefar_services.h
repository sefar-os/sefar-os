// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// What Sefar Browser puts in place of the headless library's empty parts.
// Set before the first browser context is made, never changed after.
#ifndef SEFAR_BROWSER_SEFAR_SERVICES_H_
#define SEFAR_BROWSER_SEFAR_SERVICES_H_

#include "base/memory/raw_ptr.h"
#include "base/no_destructor.h"

namespace content {
class DownloadManagerDelegate;
class PermissionControllerDelegate;
}  // namespace content

namespace sefar_browser {
struct Services {
  raw_ptr<content::DownloadManagerDelegate> downloads = nullptr;
  raw_ptr<content::PermissionControllerDelegate> permissions = nullptr;
};
inline Services& GetServices() {
  static base::NoDestructor<Services> services;
  return *services;
}
}  // namespace sefar_browser
#endif
