// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Downloads of Sefar Browser. Every file goes to the person's Downloads
// folder under a name nothing else has, and is never opened by itself.
#ifndef SEFAR_BROWSER_SEFAR_DOWNLOADS_H_
#define SEFAR_BROWSER_SEFAR_DOWNLOADS_H_

#include <map>
#include <set>
#include <string>
#include <utility>

#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/functional/bind.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/ref_counted_memory.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/task/sequenced_task_runner.h"
#include "base/task/thread_pool.h"
#include "base/timer/timer.h"
#include "base/values.h"
#include "components/download/public/common/download_item.h"
#include "components/download/public/common/download_target_info.h"
#include "content/public/browser/download_item_utils.h"
#include "content/public/browser/download_manager.h"
#include "content/public/browser/download_manager_delegate.h"
#include "content/public/browser/web_contents.h"
#include "net/base/filename_util.h"
#include "ui/base/page_transition_types.h"
#include "url/gurl.h"
#include "url/origin.h"

namespace sefar_browser {
class Downloads final : public content::DownloadManagerDelegate,
                        public content::DownloadManager::Observer,
                        public download::DownloadItem::Observer {
 public:
  using Item = download::DownloadItem;
  // May this page download one more file?
  using Allow = base::RepeatingCallback<
      void(content::WebContents*, base::OnceCallback<void(bool)>)>;

  void Open(const base::FilePath& folder,
            base::RepeatingClosure changed,
            Allow allow) {
    folder_ = folder;
    changed_ = std::move(changed);
    allow_ = std::move(allow);
    files_ = base::ThreadPool::CreateSequencedTaskRunner(
        {base::MayBlock(), base::TaskShutdownBehavior::BLOCK_SHUTDOWN});
  }
  // PDF files that a page shows are kept in `folder` while they are looked at.
  using Show = base::RepeatingCallback<void(content::WebContents*,
                                            const GURL&,
                                            const std::string& name,
                                            const base::FilePath&)>;
  void ShowPdf(const base::FilePath& folder, Show show) {
    pdfs_ = folder;
    show_ = std::move(show);
    files_->PostTask(FROM_HERE,
                     base::BindOnce(base::IgnoreResult(&base::DeletePathRecursively),
                                    pdfs_));
  }
  void Watch(content::DownloadManager* manager) {
    manager_ = manager;
    manager->AddObserver(this);
  }

  base::ListValue List() const {
    base::ListValue out;
    for (auto it = items_.rbegin(); it != items_.rend(); ++it) {
      const Item& item = *it->second;
      base::DictValue line;
      line.Set("id", static_cast<int>(it->first));
      auto name = item.GetFileNameToReportUser();
      line.Set("name", name.empty() ? item.GetSuggestedFilename() : name.value());
      line.Set("site", url::Origin::Create(item.GetURL()).host());
      const auto state = item.GetState();
      line.Set("state", state == Item::COMPLETE      ? "done"
                        : state == Item::CANCELLED   ? "cancelled"
                        : state == Item::INTERRUPTED ? "failed"
                        : item.IsPaused()            ? "paused"
                                                     : "running");
      line.Set("got", static_cast<double>(item.GetReceivedBytes()));
      line.Set("total", static_cast<double>(item.GetTotalBytes()));
      if (state == Item::INTERRUPTED) {
        line.Set("why", Why(item.GetLastReason()));
        line.Set("again", item.CanResume());
      }
      out.Append(std::move(line));
    }
    return out;
  }
  bool Running() const {
    for (const auto& [id, item] : items_) {
      if (item->GetState() == Item::IN_PROGRESS)
        return true;
    }
    return false;
  }
  void Command(int id, const std::string& what) {
    auto it = items_.find(static_cast<uint32_t>(id));
    if (it == items_.end())
      return;
    Item* item = it->second;
    if (what == "cancel")
      item->Cancel(true);
    else if (what == "pause")
      item->Pause();
    else if (what == "resume")
      item->Resume(true);
    else if (what == "forget" && item->GetState() != Item::IN_PROGRESS)
      item->Remove();  // The line, not the file.
  }
  // A file made here (a page as PDF). Told the name it got, empty: failed.
  void Save(const GURL& page,
            const std::string& name,
            const std::string& mime,
            scoped_refptr<base::RefCountedMemory> bytes,
            base::OnceCallback<void(const std::string&)> done) {
    files_->PostTaskAndReplyWithResult(
        FROM_HERE,
        base::BindOnce(
            [](const base::FilePath& folder, const GURL& page,
               const std::string& name, const std::string& mime,
               scoped_refptr<base::RefCountedMemory> bytes) {
              const base::FilePath path =
                  Name(folder, page, std::string(), name, mime);
              if (path.empty())
                return std::string();
              const base::FilePath part = path.AddExtension(kPart);
              const bool ok = base::WriteFile(part, *bytes) &&
                              base::ReplaceFile(part, path, nullptr);
              if (!ok)
                base::DeleteFile(part);
              Taken().erase(path);
              return ok ? path.BaseName().value() : std::string();
            },
            folder_, page, name, mime, std::move(bytes)),
        std::move(done));
  }
  // The window closes: what is not finished leaves nothing behind.
  void Stop() {
    timer_.Stop();
    changed_.Reset();
    weak_.InvalidateWeakPtrs();
    for (auto& [id, item] : items_) {
      item->RemoveObserver(this);
      const auto state = item->GetState();
      if (state != Item::IN_PROGRESS && state != Item::INTERRUPTED)
        continue;
      const base::FilePath part = item->GetFullPath();
      item->Cancel(true);
      if (part.Extension() == kPart)
        files_->PostTask(FROM_HERE,
                         base::BindOnce(base::IgnoreResult(&base::DeleteFile), part));
    }
    items_.clear();
    if (manager_)
      manager_->RemoveObserver(this);
    manager_ = nullptr;
  }

  // content::DownloadManagerDelegate:
  void GetNextId(content::DownloadIdCallback callback) override {
    std::move(callback).Run(next_++);
  }
  bool DetermineDownloadTarget(Item* item,
                               download::DownloadTargetCallback* done) override {
    files_->PostTaskAndReplyWithResult(
        FROM_HERE,
        base::BindOnce(&Name, IsShown(item) ? pdfs_ : folder_, item->GetURL(),
                       item->GetContentDisposition(),
                       item->GetSuggestedFilename(), item->GetMimeType()),
        base::BindOnce(
            [](download::DownloadTargetCallback done, base::FilePath path) {
              download::DownloadTargetInfo info;
              if (path.empty()) {
                info.interrupt_reason =
                    download::DOWNLOAD_INTERRUPT_REASON_FILE_FAILED;
              } else {
                info.target_path = path;
                info.intermediate_path = path.AddExtension(kPart);
              }
              std::move(done).Run(std::move(info));
            },
            std::move(*done)));
    return true;
  }
  bool ShouldAutomaticallyOpenFile(const GURL&, const base::FilePath&) override {
    return false;
  }
  void CheckDownloadAllowed(
      const content::WebContents::Getter& page,
      const GURL& url,
      const std::string& method,
      std::optional<url::Origin> initiator,
      bool from_redirect,
      bool content_initiated,
      const std::string& mime_type,
      std::optional<ui::PageTransition> transition,
      content::CheckDownloadAllowedCallback done) override {
    auto* contents = page.Run();
    // A page's link to a file arrives as a navigation, not "content
    // initiated". What the person typed or saved from the menu is theirs.
    const bool by_page =
        content_initiated ||
        (transition &&
         ui::PageTransitionCoreTypeIs(*transition, ui::PAGE_TRANSITION_LINK));
    if (!by_page || !contents || !allow_)
      std::move(done).Run(true);
    else
      allow_.Run(contents, std::move(done));
  }

  // content::DownloadManager::Observer:
  void OnDownloadCreated(content::DownloadManager*, Item* item) override {
    if (item->IsTransient())
      return;
    items_[item->GetId()] = item;
    item->AddObserver(this);
    LOG(INFO) << "Sefar download started";
    Changed();
  }
  void ManagerGoingDown(content::DownloadManager*) override {
    manager_ = nullptr;
  }

  // download::DownloadItem::Observer:
  void OnDownloadUpdated(Item* item) override {
    if (item->IsDone() && !told_.contains(item->GetId())) {
      told_.insert(item->GetId());
      if (IsShown(item) && item->GetState() == Item::COMPLETE) {
        const base::FilePath path = item->GetTargetFilePath();
        show_.Run(content::DownloadItemUtils::GetWebContents(item),
                  item->GetURL(), path.BaseName().value(), path);
        // Off the list, outside of the item's own notification.
        base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
            FROM_HERE, base::BindOnce(&Downloads::Command, weak_.GetWeakPtr(),
                                      static_cast<int>(item->GetId()), "forget"));
      }
      LOG(INFO) << "Sefar download ended state=" << int(item->GetState())
                << " reason=" << int(item->GetLastReason())
                << " bytes=" << item->GetReceivedBytes();
      Release(item->GetTargetFilePath());
    } else if (item->GetState() == Item::IN_PROGRESS) {
      told_.erase(item->GetId());
    }
    Changed();
  }
  void OnDownloadDestroyed(Item* item) override {
    item->RemoveObserver(this);
    Release(item->GetTargetFilePath());
    items_.erase(item->GetId());
    told_.erase(item->GetId());
    Changed();
  }

 private:
  static constexpr char kPart[] = ".part";

  // A PDF that a page opened, not one sent or saved as a file.
  bool IsShown(const Item* item) const {
    return show_ && !pdfs_.empty() && item->GetMimeType() == "application/pdf" &&
           item->GetTargetDisposition() != Item::TARGET_DISPOSITION_PROMPT &&
           !base::StartsWith(item->GetContentDisposition(), "attachment",
                             base::CompareCase::INSENSITIVE_ASCII);
  }

  // Names given to downloads that are not finished. Used on files_ only.
  static std::set<base::FilePath>& Taken() {
    static base::NoDestructor<std::set<base::FilePath>> taken;
    return *taken;
  }
  static base::FilePath Name(const base::FilePath& folder,
                             const GURL& url,
                             const std::string& disposition,
                             const std::string& suggested,
                             const std::string& mime) {
    if (!base::CreateDirectory(folder))
      return base::FilePath();
    base::FilePath name = net::GenerateFileName(url, disposition, std::string(),
                                                suggested, mime, "download");
    // Room for " (999)" and ".part" within the 255 bytes of a name.
    constexpr size_t kLongest = 230;
    if (name.value().size() > kLongest) {
      std::string end = name.Extension();
      if (end.size() > 20)
        end.clear();
      const std::string start = name.value();
      name = base::FilePath(
          std::string(base::TruncateUTF8ToByteSize(start, kLongest - end.size())) +
          end);
    }
    const base::FilePath wanted = folder.Append(name.BaseName());
    for (int n = 0; n < 1000; ++n) {
      const base::FilePath path =
          n ? wanted.InsertBeforeExtensionASCII(" (" + base::NumberToString(n) + ")")
            : wanted;
      if (Taken().contains(path) || base::PathExists(path) ||
          base::PathExists(path.AddExtension(kPart)))
        continue;
      Taken().insert(path);
      return path;
    }
    return base::FilePath();
  }
  void Release(const base::FilePath& path) {
    if (!path.empty())
      files_->PostTask(FROM_HERE, base::BindOnce(
                                      [](const base::FilePath& path) {
                                        Taken().erase(path);
                                      },
                                      path));
  }
  static const char* Why(download::DownloadInterruptReason reason) {
    if (reason == download::DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE ||
        reason == download::DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE)
      return "space";
    if (reason < download::DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED)
      return "file";
    if (reason < download::DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED)
      return "network";
    return "server";
  }
  // Told at most four times a second.
  void Changed() {
    if (changed_ && !timer_.IsRunning())
      timer_.Start(FROM_HERE, base::Milliseconds(250), changed_);
  }

  base::FilePath folder_;
  base::FilePath pdfs_;
  Show show_;
  base::RepeatingClosure changed_;
  Allow allow_;
  scoped_refptr<base::SequencedTaskRunner> files_;
  raw_ptr<content::DownloadManager> manager_ = nullptr;
  std::map<uint32_t, raw_ptr<Item>> items_;
  std::set<uint32_t> told_;
  uint32_t next_ = 1;
  base::OneShotTimer timer_;
  base::WeakPtrFactory<Downloads> weak_{this};
};
}  // namespace sefar_browser
#endif
