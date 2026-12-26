// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// What a site may do. The person is asked only for what this system can do;
// everything else is refused at once.
#ifndef SEFAR_BROWSER_SEFAR_PERMISSIONS_H_
#define SEFAR_BROWSER_SEFAR_PERMISSIONS_H_

#include <sys/syscall.h>
#include <unistd.h>

#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "content/public/browser/permission_controller_delegate.h"
#include "content/public/browser/permission_request_description.h"
#include "content/public/browser/permission_result.h"
#include "content/public/browser/render_frame_host.h"
#include "third_party/blink/public/common/permissions/permission_utils.h"
#include "third_party/blink/public/mojom/permissions/permission_status.mojom.h"
#include "url/origin.h"

namespace sefar_browser {
class Permissions final : public content::PermissionControllerDelegate {
 public:
  using Status = blink::mojom::PermissionStatus;
  using Type = blink::PermissionType;
  // The person's earlier answer, if it was kept.
  using Saved = base::RepeatingCallback<std::optional<bool>(
      const url::Origin&, const std::string& kind)>;
  using Ask = base::RepeatingCallback<void(content::RenderFrameHost*,
                                           const std::string& kind,
                                           base::OnceCallback<void(bool)>)>;
  void Open(Saved saved, Ask ask) {
    saved_ = std::move(saved);
    ask_ = std::move(ask);
  }

  void RequestPermissionsFromCurrentDocument(
      content::RenderFrameHost* frame,
      const content::PermissionRequestDescription& wanted,
      base::OnceCallback<void(const std::vector<content::PermissionResult>&)>
          done) override {
    const url::Origin site = frame->GetLastCommittedOrigin();
    std::vector<content::PermissionResult> results;
    std::string kind;
    bool mixed = false;
    for (const auto& permission : wanted.permissions) {
      const Type type = blink::PermissionDescriptorToPermissionType(permission);
      const Status status = For(type, site);
      results.emplace_back(status);
      if (status == Status::ASK && *Kind(type)) {
        mixed |= !kind.empty() && kind != Kind(type);
        kind = Kind(type);
      }
    }
    // Pages ask for one kind of thing at a time.
    if (kind.empty() || mixed) {
      std::move(done).Run(results);
      return;
    }
    ask_.Run(frame, kind,
             base::BindOnce(
                 [](std::vector<content::PermissionResult> results,
                    base::OnceCallback<void(
                        const std::vector<content::PermissionResult>&)> done,
                    bool yes) {
                   for (auto& result : results) {
                     if (result.status == Status::ASK)
                       result = content::PermissionResult(
                           yes ? Status::GRANTED : Status::DENIED);
                   }
                   std::move(done).Run(results);
                 },
                 std::move(results), std::move(done)));
  }
  Status GetPermissionStatus(const blink::mojom::PermissionDescriptorPtr& what,
                             const GURL& site,
                             const GURL& embedding) override {
    return For(blink::PermissionDescriptorToPermissionType(what),
               url::Origin::Create(site));
  }
  content::PermissionResult GetPermissionResultForOriginWithoutContext(
      const blink::mojom::PermissionDescriptorPtr& what,
      const url::Origin& site,
      const url::Origin& embedding) override {
    return content::PermissionResult(
        For(blink::PermissionDescriptorToPermissionType(what), site));
  }
  content::PermissionResult GetPermissionResultForCurrentDocument(
      const blink::mojom::PermissionDescriptorPtr& what,
      content::RenderFrameHost* frame,
      bool should_include_device_status) override {
    return content::PermissionResult(
        For(blink::PermissionDescriptorToPermissionType(what),
            frame->GetLastCommittedOrigin()));
  }
  content::PermissionResult GetPermissionResultForWorker(
      const blink::mojom::PermissionDescriptorPtr& what,
      content::RenderProcessHost* process,
      const GURL& worker) override {
    return content::PermissionResult(
        For(blink::PermissionDescriptorToPermissionType(what),
            url::Origin::Create(worker)));
  }
  void ResetPermission(blink::PermissionType,
                       const GURL&,
                       const GURL&) override {}

  // Has this computer a microphone? (the kernel's MIC call)
  static bool Microphone() { return syscall(89, 1L) == 1; }

 private:
  // The name of what the person can be asked for; empty: never asked.
  static const char* Kind(Type type) {
    switch (type) {
      case Type::CLIPBOARD_READ_WRITE:
        return "clipboard";
      case Type::LOCAL_NETWORK_ACCESS:
      case Type::LOCAL_NETWORK:
      case Type::LOOPBACK_NETWORK:
        return "network";
      case Type::AUDIO_CAPTURE:
        return "microphone";
      default:
        return "";
    }
  }
  Status For(Type type, const url::Origin& site) const {
    switch (type) {
      // Text a page puts on the clipboard after a click.
      case Type::CLIPBOARD_SANITIZED_WRITE:
        return Status::GRANTED;
      // No such device or service here.
      case Type::NOTIFICATIONS:
      case Type::GEOLOCATION:
      case Type::GEOLOCATION_APPROXIMATE:
      case Type::VIDEO_CAPTURE:
      case Type::CAMERA_PAN_TILT_ZOOM:
      case Type::DISPLAY_CAPTURE:
      case Type::MIDI:
      case Type::MIDI_SYSEX:
      case Type::NFC:
      case Type::SMART_CARD:
      case Type::PUBLIC_KEY_CREDENTIALS_REMOTE_CLIENT_DATA_JSON:
        return Status::DENIED;
      case Type::AUDIO_CAPTURE:
        if (!Microphone())
          return Status::DENIED;
        break;
      default:
        break;
    }
    if (*Kind(type) && saved_ && !site.opaque()) {
      if (auto answer = saved_.Run(site, Kind(type)))
        return *answer ? Status::GRANTED : Status::DENIED;
    }
    return Status::ASK;
  }

  Saved saved_;
  Ask ask_;
};
}  // namespace sefar_browser
#endif
