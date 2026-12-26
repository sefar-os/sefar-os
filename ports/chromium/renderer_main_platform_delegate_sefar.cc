#include "content/renderer/renderer_main_platform_delegate.h"

#include <sys/syscall.h>
#include <unistd.h>

namespace content {
RendererMainPlatformDelegate::RendererMainPlatformDelegate(
    const MainFunctionParams&) {}
RendererMainPlatformDelegate::~RendererMainPlatformDelegate() = default;
void RendererMainPlatformDelegate::PlatformInitialize() {}
void RendererMainPlatformDelegate::PlatformUninitialize() {}

bool RendererMainPlatformDelegate::EnableSandbox() {
  // SPAWN_WORKER starts with no capabilities. Narrow again at renderer
  // entry and fail closed if the kernel cannot enforce the restriction.
  return syscall(__NR_sandbox, 0L, 0L, 0L, 0L, 0L, 0L) == 0;
}
}  // namespace content
