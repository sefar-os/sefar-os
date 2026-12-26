// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// What Sefar Browser keeps between sessions besides Chromium's own files
// (cookies, sites' storage): bookmarks, shortcuts, the search engine, zoom
// levels and the history. The toolbar page has no storage of its own.
//
// Two JSON files in the profile folder, each replaced as a whole through a
// temporary file and a rename, so a crash leaves the old one or the new one.
// Without a profile folder (the system on a USB drive) nothing is written.
#ifndef SEFAR_BROWSER_SEFAR_STORE_H_
#define SEFAR_BROWSER_SEFAR_STORE_H_

#include <fcntl.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#include <algorithm>
#include <cerrno>
#include <cstring>
#include <memory>
#include <optional>
#include <string>
#include <utility>

#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/files/important_file_writer.h"
#include "base/i18n/case_conversion.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/logging.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/thread_pool.h"
#include "base/threading/platform_thread.h"
#include "base/time/time.h"
#include "base/values.h"
#include "url/gurl.h"
#include "url/origin.h"

namespace sefar_browser {

// Held while this process uses the profile. Chromium's own files have no
// other protection: file locks are not enforced by the kernel. The name
// lives in /tmp, a socket nobody answers means its owner has ended.
class ProfileLock {
 public:
  ProfileLock() = default;
  ProfileLock(const ProfileLock&) = delete;
  ProfileLock& operator=(const ProfileLock&) = delete;
  ~ProfileLock() {
    if (fd_ >= 0) {
      unlink(address_.sun_path);
      close(fd_);
    }
  }
  // Waits up to ten seconds for a browser that is still closing.
  bool Take() {
    address_.sun_family = AF_UNIX;
    snprintf(address_.sun_path, sizeof(address_.sun_path),
             "/tmp/.sefar-browser-%u", static_cast<unsigned>(getuid()));
    for (int tries = 0; tries < 100; tries++) {
      const int fd = socket(AF_UNIX, SOCK_STREAM, 0);
      if (fd < 0)
        return false;
      fcntl(fd, F_SETFD, FD_CLOEXEC);
      const auto* name = reinterpret_cast<const sockaddr*>(&address_);
      if (bind(fd, name, sizeof(address_)) == 0 && listen(fd, 1) == 0) {
        fd_ = fd;
        return true;
      }
      const int error = errno;
      close(fd);
      if (error != EADDRINUSE && error != EEXIST) {
        LOG(WARNING) << "Sefar profile lock: " << strerror(error);
        return false;
      }
      const int other = socket(AF_UNIX, SOCK_STREAM, 0);
      const bool alive =
          other >= 0 && connect(other, name, sizeof(address_)) == 0;
      if (other >= 0)
        close(other);
      if (!alive)
        unlink(address_.sun_path);
      else
        base::PlatformThread::Sleep(base::Milliseconds(100));
    }
    return false;
  }

 private:
  int fd_ = -1;
  sockaddr_un address_{};
};

class Store {
 public:
  static constexpr size_t kMaxSaved = 1000;
  static constexpr size_t kMaxHistory = 5000;
  static constexpr size_t kMaxText = 300;
  static constexpr size_t kMaxUrl = 8000;

  // Before the browser starts, while reading files is still allowed.
  void Load(const base::FilePath& profile) {
    if (profile.empty())
      return;
    dir_ = profile.Append("Sefar");
    if (!base::CreateDirectory(dir_)) {
      LOG(ERROR) << "Sefar profile folder cannot be made";
      dir_.clear();
      return;
    }
    settings_.Load(dir_.Append("settings.json"));
    history_.Load(dir_.Append("history.json"));
  }
  // Once there are threads to write on.
  void Open() {
    if (dir_.empty())
      return;
    auto runner = base::ThreadPool::CreateSequencedTaskRunner(
        {base::MayBlock(), base::TaskShutdownBehavior::BLOCK_SHUTDOWN});
    settings_.Open(runner);
    history_.Open(runner);
  }
  void Flush() {
    settings_.Flush();
    history_.Flush();
  }
  bool saved() const { return !dir_.empty(); }

  // Everything the toolbar shows, without the history.
  base::DictValue ForToolbar() {
    base::DictValue out;
    out.Set("bookmarks", List("bookmarks").Clone());
    out.Set("links", List("links").Clone());
    const auto* engine = settings_.value.FindString("engine");
    out.Set("engine", engine ? *engine : std::string());
    out.Set("saved", saved());
    out.Set("sites", settings_.value.EnsureDict("sites")->Clone());
    return out;
  }

  // list: "bookmarks" or "links".
  bool Add(const std::string& list, const std::string& name, const GURL& url) {
    if (!IsList(list) || !Usable(url) || name.empty())
      return false;
    auto& items = List(list);
    if (items.size() >= kMaxSaved)
      return false;
    base::DictValue item;
    item.Set("name", Cut(name));
    item.Set("url", url.spec());
    items.Append(std::move(item));
    settings_.Save();
    return true;
  }
  bool Remove(const std::string& list, const std::string& url) {
    if (!IsList(list))
      return false;
    auto& items = List(list);
    for (auto it = items.begin(); it != items.end(); ++it) {
      const auto* saved = it->is_dict() ? it->GetDict().FindString("url") : nullptr;
      if (saved && *saved == url) {
        items.erase(it);
        settings_.Save();
        return true;
      }
    }
    return false;
  }
  void SetEngine(const std::string& name) {
    settings_.value.Set("engine", Cut(name));
    settings_.Save();
  }

  // What a site may do: {"https://a.example": {"clipboard": true}}.
  std::optional<bool> Site(const url::Origin& site, const std::string& kind) {
    const auto* saved = settings_.value.EnsureDict("sites")->FindDict(site.Serialize());
    return saved ? saved->FindBool(kind) : std::nullopt;
  }
  void SetSite(const url::Origin& site, const std::string& kind, bool yes) {
    auto* sites = settings_.value.EnsureDict("sites");
    const std::string name = site.Serialize();
    if (site.opaque() || name.size() > kMaxText ||
        (sites->size() >= kMaxSaved && !sites->contains(name)))
      return;
    sites->EnsureDict(name)->Set(kind, yes);
    settings_.Save();
  }
  void ForgetSite(const std::string& site, const std::string& kind) {
    auto* sites = settings_.value.EnsureDict("sites");
    auto* saved = sites->FindDict(site);
    if (!saved)
      return;
    saved->Remove(kind);
    if (saved->empty())
      sites->Remove(site);
    settings_.Save();
  }

  const base::DictValue& Zoom() { return *settings_.value.EnsureDict("zoom"); }
  void SetZoom(const std::string& host, double level) {
    if (host.empty() || host.size() > kMaxText)
      return;
    auto* zoom = settings_.value.EnsureDict("zoom");
    if (level == 0)
      zoom->Remove(host);
    else if (zoom->size() < kMaxSaved || zoom->contains(host))
      zoom->Set(host, level);
    settings_.Save();
  }

  // One entry for each page, the last visited at the end.
  void Visit(const GURL& url, const std::string& title) {
    if (!Usable(url))
      return;
    auto& items = *history_.value.EnsureList("pages");
    const std::string spec = url.spec();
    for (auto it = items.begin(); it != items.end(); ++it) {
      if (IsPage(*it, spec)) {
        items.erase(it);
        break;
      }
    }
    if (items.size() >= kMaxHistory)
      items.erase(items.begin());
    base::DictValue item;
    item.Set("url", spec);
    item.Set("title", Cut(title));
    item.Set("time", base::Time::Now().InSecondsFSinceUnixEpoch());
    items.Append(std::move(item));
    history_.Save();
  }
  // The title often arrives after the page. It is among the last visited.
  void SetTitle(const GURL& url, const std::string& title) {
    auto& items = *history_.value.EnsureList("pages");
    const std::string spec = url.spec();
    size_t seen = 0;
    for (auto it = items.rbegin(); it != items.rend() && seen < 64; ++it, ++seen) {
      if (IsPage(*it, spec)) {
        it->GetDict().Set("title", Cut(title));
        history_.Save();
        return;
      }
    }
  }
  // The last visited first. One more than |most| tells that there are more.
  base::ListValue Find(const std::string& query, double from, double to,
                       size_t skip, size_t most) {
    const auto wanted = base::i18n::ToLower(base::UTF8ToUTF16(query));
    base::ListValue out;
    auto& items = *history_.value.EnsureList("pages");
    for (auto it = items.rbegin(); it != items.rend() && out.size() < most; ++it) {
      if (!it->is_dict())
        continue;
      const auto* url = it->GetDict().FindString("url");
      const auto* title = it->GetDict().FindString("title");
      if (!url)
        continue;
      const auto text = base::i18n::ToLower(
          base::UTF8ToUTF16(*url + " " + (title ? *title : std::string())));
      const double time = it->GetDict().FindDouble("time").value_or(0);
      if (time < from || time >= to ||
          (!wanted.empty() && text.find(wanted) == std::u16string::npos))
        continue;
      if (skip)
        --skip;
      else
        out.Append(it->Clone());
    }
    return out;
  }
  void Forget(const std::string& url) {
    auto& items = *history_.value.EnsureList("pages");
    for (auto it = items.begin(); it != items.end(); ++it) {
      if (IsPage(*it, url)) {
        items.erase(it);
        history_.Save();
        return;
      }
    }
  }
  void ForgetAll() {
    history_.value.clear();
    history_.Save();
  }

  static bool Usable(const GURL& url) {
    return url.is_valid() && url.SchemeIsHTTPOrHTTPS() && !url.has_username() &&
           !url.has_password() && url.spec().size() <= kMaxUrl;
  }

 private:
  struct File : base::ImportantFileWriter::DataSerializer {
    void Load(const base::FilePath& from) {
      path = from;
      std::string text;
      if (!base::ReadFileToStringWithMaxSize(path, &text, 32 << 20))
        return;
      if (auto read = base::JSONReader::ReadDict(text, base::JSON_PARSE_RFC)) {
        value = std::move(*read);
        return;
      }
      // Never write over a file that did not read: keep it beside.
      LOG(ERROR) << "Sefar saved file is damaged: " << path.BaseName();
      base::ReplaceFile(path, path.AddExtension("damaged"), nullptr);
    }
    void Open(scoped_refptr<base::SequencedTaskRunner> runner) {
      writer = std::make_unique<base::ImportantFileWriter>(
          path, std::move(runner), base::Seconds(2));
    }
    void Save() {
      if (writer)
        writer->ScheduleWrite(this);
    }
    void Flush() {
      if (writer && writer->HasPendingWrite())
        writer->DoScheduledWrite();
    }
    std::optional<std::string> SerializeData() override {
      return base::WriteJson(value);
    }
    base::FilePath path;
    base::DictValue value;
    std::unique_ptr<base::ImportantFileWriter> writer;
  };

  static bool IsList(const std::string& name) {
    return name == "bookmarks" || name == "links";
  }
  static bool IsPage(const base::Value& item, const std::string& url) {
    const auto* saved = item.is_dict() ? item.GetDict().FindString("url") : nullptr;
    return saved && *saved == url;
  }
  static std::string Cut(const std::string& text) {
    return base::UTF16ToUTF8(base::UTF8ToUTF16(text).substr(0, kMaxText));
  }
  base::ListValue& List(const std::string& name) {
    return *settings_.value.EnsureList(name);
  }

  base::FilePath dir_;
  File settings_;
  File history_;
};

}  // namespace sefar_browser
#endif
