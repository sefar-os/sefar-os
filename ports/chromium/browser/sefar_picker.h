// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Choosing files for a page. The browser lists folders and opens them; the
// toolbar page only draws the names and tells which were pressed.
#ifndef SEFAR_BROWSER_SEFAR_PICKER_H_
#define SEFAR_BROWSER_SEFAR_PICKER_H_

#include <algorithm>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "base/files/file_enumerator.h"
#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/functional/bind.h"
#include "base/i18n/case_conversion.h"
#include "base/memory/weak_ptr.h"
#include "base/strings/string_util.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/thread_pool.h"
#include "base/values.h"
#include "content/public/browser/file_select_listener.h"
#include "net/base/mime_util.h"
#include "third_party/blink/public/mojom/choosers/file_chooser.mojom.h"

namespace sefar_browser {
class Picker {
 public:
  using Params = blink::mojom::FileChooserParams;
  using Show = base::RepeatingCallback<void(const base::DictValue&)>;

  static bool Can(Params::Mode mode) {
    return mode == Params::Mode::kOpen || mode == Params::Mode::kOpenMultiple ||
           mode == Params::Mode::kUploadFolder;
  }
  Picker(const base::FilePath& home,
         scoped_refptr<content::FileSelectListener> listener,
         const Params& params,
         Show show)
      : home_(home),
        listener_(std::move(listener)),
        mode_(params.mode),
        show_(std::move(show)) {
    for (const auto& type : params.accept_types) {
      const std::string text = base::ToLowerASCII(base::UTF16ToUTF8(type));
      if (text.starts_with(".")) {
        wanted_.insert(text);
        continue;
      }
      std::vector<base::FilePath::StringType> ends;
      net::GetExtensionsForMimeType(text, &ends);
      for (const auto& end : ends)
        wanted_.insert("." + end);
    }
    folder_ = root_ = home_;
    List();
  }
  ~Picker() {
    if (listener_)
      listener_->FileSelectionCanceled();
  }

  // A place in the side list: the person's folders, or the USB drives.
  void Place(const std::string& name) {
    if (name == "Home")
      folder_ = root_ = home_;
    else if (name == "USB")
      folder_ = root_ = base::FilePath("/media");
    else if (name == "Documents" || name == "Downloads" || name == "Pictures")
      folder_ = root_ = home_.Append(name);
    List();
  }
  void Enter(const std::string& name) {
    if (Plain(name))
      folder_ = folder_.Append(name);
    List();
  }
  // Not above the place it started from.
  void Up() {
    if (folder_ != root_)
      folder_ = folder_.DirName();
    List();
  }
  void All(bool all) {
    all_ = all;
    List();
  }
  // The names pressed; for a folder, the one on show. Afterwards the picker
  // is finished.
  void Choose(const base::ListValue* names) {
    if (mode_ == Params::Mode::kUploadFolder) {
      base::ThreadPool::PostTaskAndReplyWithResult(
          FROM_HERE, {base::MayBlock(), base::TaskPriority::USER_BLOCKING},
          base::BindOnce(&Inside, folder_),
          base::BindOnce(
              [](scoped_refptr<content::FileSelectListener> listener,
                 base::FilePath folder, std::vector<base::FilePath> files) {
                Give(listener, files, folder, Params::Mode::kUploadFolder);
              },
              std::move(listener_), folder_));
      return;
    }
    std::vector<base::FilePath> files;
    if (names) {
      for (const auto& name : *names) {
        if (name.is_string() && Plain(name.GetString()))
          files.push_back(folder_.Append(name.GetString()));
      }
    }
    if (mode_ == Params::Mode::kOpen && files.size() > 1)
      files.resize(1);
    if (files.empty())
      std::exchange(listener_, nullptr)->FileSelectionCanceled();
    else
      Give(std::exchange(listener_, nullptr), files, base::FilePath(), mode_);
  }

 private:
  struct Line {
    std::string name;
    bool folder = false;
    int64_t size = 0;
    double time = 0;
  };
  struct Found {
    std::vector<Line> lines;
    bool open = false;
    bool more = false;
    bool usb = false;
  };
  static constexpr size_t kMost = 2000;
  static constexpr size_t kMostInFolder = 10000;

  static bool Plain(const std::string& name) {
    return !name.empty() && name != "." && name != ".." &&
           name.find('/') == std::string::npos &&
           name.find('\0') == std::string::npos;
  }
  static void Give(scoped_refptr<content::FileSelectListener> listener,
                   const std::vector<base::FilePath>& files,
                   const base::FilePath& folder,
                   Params::Mode mode) {
    std::vector<blink::mojom::FileChooserFileInfoPtr> out;
    for (const auto& file : files) {
      out.push_back(blink::mojom::FileChooserFileInfo::NewNativeFile(
          blink::mojom::NativeFileInfo::New(file, std::u16string(),
                                            std::vector<std::u16string>())));
    }
    listener->FileSelected(std::move(out), folder, mode);
  }
  // Files of a folder and the folders in it. Links are not followed.
  static std::vector<base::FilePath> Inside(const base::FilePath& folder) {
    std::vector<base::FilePath> files;
    base::FileEnumerator all(
        folder, true,
        base::FileEnumerator::FILES | base::FileEnumerator::SHOW_SYM_LINKS);
    for (auto path = all.Next(); !path.empty() && files.size() < kMostInFolder;
         path = all.Next()) {
      if (S_ISREG(all.GetInfo().stat().st_mode))
        files.push_back(path);
    }
    return files;
  }
  static Found Look(const base::FilePath& folder,
                    const std::set<std::string>& wanted) {
    Found found;
    found.open = base::DirectoryExists(folder);
    base::FileEnumerator usb(base::FilePath("/media"), false,
                             base::FileEnumerator::DIRECTORIES);
    found.usb = !usb.Next().empty();
    base::FileEnumerator all(
        folder, false,
        base::FileEnumerator::FILES | base::FileEnumerator::DIRECTORIES);
    for (auto path = all.Next(); !path.empty(); path = all.Next()) {
      const auto info = all.GetInfo();
      Line line;
      line.name = path.BaseName().value();
      line.folder = info.IsDirectory();
      if (line.name.starts_with(".") || !base::IsStringUTF8(line.name) ||
          (!line.folder && !S_ISREG(info.stat().st_mode)))
        continue;
      if (!line.folder && !wanted.empty() &&
          !wanted.contains(base::ToLowerASCII(path.FinalExtension())))
        continue;
      if (found.lines.size() == kMost) {
        found.more = true;
        break;
      }
      line.size = info.GetSize();
      line.time = info.GetLastModifiedTime().InSecondsFSinceUnixEpoch();
      found.lines.push_back(std::move(line));
    }
    std::ranges::sort(found.lines, [](const Line& a, const Line& b) {
      if (a.folder != b.folder)
        return a.folder;
      return base::i18n::ToLower(base::UTF8ToUTF16(a.name)) <
             base::i18n::ToLower(base::UTF8ToUTF16(b.name));
    });
    return found;
  }
  void List() {
    base::ThreadPool::PostTaskAndReplyWithResult(
        FROM_HERE, {base::MayBlock(), base::TaskPriority::USER_BLOCKING},
        base::BindOnce(&Look, folder_, all_ ? std::set<std::string>() : wanted_),
        base::BindOnce(&Picker::Listed, weak_.GetWeakPtr(), folder_));
  }
  void Listed(const base::FilePath& folder, Found found) {
    if (folder != folder_)
      return;
    base::ListValue lines;
    for (auto& line : found.lines) {
      base::DictValue item;
      item.Set("name", line.name);
      item.Set("folder", line.folder);
      item.Set("size", static_cast<double>(line.size));
      item.Set("time", line.time);
      lines.Append(std::move(item));
    }
    base::DictValue out;
    out.Set("lines", std::move(lines));
    out.Set("name", folder_ == home_ ? "Home"
                    : folder_ == base::FilePath("/media")
                        ? "USB"
                        : folder_.BaseName().value());
    out.Set("up", folder_ != root_);
    out.Set("open", found.open);
    out.Set("more", found.more);
    out.Set("usb", found.usb);
    out.Set("many", mode_ == Params::Mode::kOpenMultiple);
    out.Set("whole", mode_ == Params::Mode::kUploadFolder);
    out.Set("filter", !wanted_.empty());
    out.Set("all", all_);
    show_.Run(out);
  }

  const base::FilePath home_;
  base::FilePath root_;
  base::FilePath folder_;
  scoped_refptr<content::FileSelectListener> listener_;
  const Params::Mode mode_;
  std::set<std::string> wanted_;
  bool all_ = false;
  Show show_;
  base::WeakPtrFactory<Picker> weak_{this};
};
}  // namespace sefar_browser
#endif
