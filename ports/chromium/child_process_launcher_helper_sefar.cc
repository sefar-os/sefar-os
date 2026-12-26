// Sefar worker launch for the Chromium content process manager.
#include "content/browser/child_process_launcher_helper.h"

#include "base/base_paths.h"
#include "base/logging.h"
#include "base/path_service.h"
#include "base/posix/global_descriptors.h"
#include "base/process/kill.h"
#include "base/process/launch.h"
#include "content/browser/child_process_launcher.h"
#include "content/browser/child_process_launcher_helper_posix.h"
#include "content/browser/sandboxed_process_launcher_delegate.h"
#include "content/public/browser/child_process_launcher_utils.h"
#include "content/public/browser/posix_file_descriptor_info.h"
#include "content/public/common/content_switches.h"
#include "content/public/common/result_codes.h"

namespace base {
// launch_posix.cc: a worker that may use the graphics card.
BASE_EXPORT Process LaunchSefarCardWorker(const CommandLine& cmdline,
                                          const LaunchOptions& options);
}  // namespace base

namespace content::internal {

std::optional<mojo::NamedPlatformChannel>
ChildProcessLauncherHelper::CreateNamedPlatformChannelOnLauncherThread() {
  return std::nullopt;
}

void ChildProcessLauncherHelper::BeforeLaunchOnClientThread() {
  DCHECK(client_task_runner_->RunsTasksInCurrentSequence());
}

std::unique_ptr<FileMappedForLaunch>
ChildProcessLauncherHelper::GetFilesToMap() {
  DCHECK(CurrentlyOnProcessLauncherTaskRunner());
  return CreateDefaultPosixFilesToMap(
      child_process_id(), mojo_channel_->remote_endpoint(),
      file_data_->files_to_preload, GetProcessType(), command_line());
}

bool ChildProcessLauncherHelper::IsUsingLaunchOptions() {
  return true;
}

bool ChildProcessLauncherHelper::BeforeLaunchOnLauncherThread(
    FileMappedForLaunch& files, base::LaunchOptions* options) {
  if (!options || !delegate_->GetEnvironment().empty())
    return false;
  options->fds_to_remap = files.GetMappingWithIDAdjustment(
      base::GlobalDescriptors::kBaseDescriptor);
  options->sefar_worker = true;
  options->sefar_jit = GetProcessType() == switches::kRendererProcess;
  return true;
}

ChildProcessLauncherHelper::Process
ChildProcessLauncherHelper::LaunchProcessOnLauncherThread(
    const base::LaunchOptions* options,
    std::unique_ptr<FileMappedForLaunch> files,
    bool* synchronous,
    int* result) {
  *synchronous = true;
  Process child;
  if (options && options->sefar_worker) {
    // Never inherit the desktop console. Reserve the standard descriptors
    // so a log write cannot corrupt an IPC socket that reuses descriptor 2.
    base::File null_file(base::FilePath("/dev/null"),
                         base::File::FLAG_OPEN | base::File::FLAG_READ |
                             base::File::FLAG_WRITE);
    if (null_file.IsValid()) {
      base::LaunchOptions launch = *options;
      for (int dest = 0; dest < 3; ++dest)
        launch.fds_to_remap.emplace_back(null_file.GetPlatformFile(), dest);
      // What draws gets the card, when WebGL is to draw on it. Trials of
      // that need to know what became of each drawing: it may write there.
      const bool card = GetProcessType() == switches::kGpuProcess &&
                        command_line()->HasSwitch("sefar-webgl-card");
      if (card)
        launch.fds_to_remap.back() = {STDERR_FILENO, STDERR_FILENO};
      child.process = card ? base::LaunchSefarCardWorker(*command_line(), launch)
                           : base::LaunchProcess(*command_line(), launch);
      if (GetProcessType() == switches::kGpuProcess)
        LOG(INFO) << "Sefar: drawing is in process " << child.process.Pid();
    }
  }
  *result = child.process.IsValid() ? LAUNCH_RESULT_SUCCESS
                                    : LAUNCH_RESULT_FAILURE;
  return child;
}

void ChildProcessLauncherHelper::AfterLaunchOnLauncherThread(
    const Process&, const base::LaunchOptions*) {
  file_data_.reset();
}

ChildProcessTerminationInfo ChildProcessLauncherHelper::GetTerminationInfo(
    const Process& child, bool known_dead) {
  ChildProcessTerminationInfo info;
  info.status = known_dead
                    ? base::GetKnownDeadTerminationStatus(
                          child.process.Handle(), &info.exit_code)
                    : base::GetTerminationStatus(child.process.Handle(),
                                                 &info.exit_code);
  return info;
}

bool ChildProcessLauncherHelper::TerminateProcess(const base::Process& child,
                                                  int exit_code) {
  return child.Terminate(exit_code, false);
}

void ChildProcessLauncherHelper::ForceNormalProcessTerminationSync(
    Process child) {
  child.process.Terminate(RESULT_CODE_NORMAL_EXIT, false);
  base::EnsureProcessTerminated(std::move(child.process));
}

void ChildProcessLauncherHelper::ApplyProcessPriorityOnLauncherThread(
    base::Process&, base::Process::Priority) {
  // Sefar currently provides a single scheduling priority.
}

base::File OpenFileToShare(const base::FilePath& path,
                           base::MemoryMappedFile::Region* region) {
  base::FilePath directory;
  if (path.IsAbsolute() || path.ReferencesParent() ||
      !base::PathService::Get(base::DIR_EXE, &directory))
    return base::File();
  *region = base::MemoryMappedFile::Region::kWholeFile;
  return base::File(directory.Append(path),
                    base::File::FLAG_OPEN | base::File::FLAG_READ);
}

}  // namespace content::internal
