// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// The passwords a person chose to save (docs/passwords-plan.md).
//
// One file in the profile folder, sealed as a whole with AES-256-GCM under a
// key that the desktop hands over through a pipe when it starts the browser.
// The desktop has that key only while the person is logged in. Without it
// nothing is read, written or offered.
//
// Passwords never go to the toolbar, to another site or into the log.
#ifndef SEFAR_BROWSER_SEFAR_PASSWORDS_H_
#define SEFAR_BROWSER_SEFAR_PASSWORDS_H_

#include <fcntl.h>
#include <unistd.h>

#include <algorithm>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/files/important_file_writer.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/json/string_escape.h"
#include "base/logging.h"
#include "base/posix/eintr_wrapper.h"
#include "base/task/thread_pool.h"
#include "base/values.h"
#include "crypto/aead.h"
#include "crypto/random.h"
#include "net/base/url_util.h"
#include "url/origin.h"

namespace sefar_browser {

struct Login {
  url::Origin site;
  std::string name;
  std::string password;
};

class Passwords {
 public:
  static constexpr size_t kMaxLogins = 1000;
  static constexpr size_t kMaxName = 300;
  static constexpr size_t kMaxPassword = 1000;
  static constexpr size_t kKey = 32;

  // The key from standard input, which is then closed for good: called before
  // there is another thread or process. Empty unless it is exactly a key.
  static std::string TakeKey() {
    std::string key(kKey + 1, '\0');
    size_t got = 0;
    while (got < key.size()) {
      const ssize_t n =
          HANDLE_EINTR(read(STDIN_FILENO, key.data() + got, key.size() - got));
      if (n <= 0)
        break;
      got += n;
    }
    const int nothing = open("/dev/null", O_RDONLY);
    if (nothing >= 0) {
      dup2(nothing, STDIN_FILENO);
      if (nothing != STDIN_FILENO)
        close(nothing);
    } else {
      close(STDIN_FILENO);
    }
    key.resize(got == kKey ? kKey : 0);
    return key;
  }

  // Before the browser starts, while reading files is still allowed.
  void Load(const base::FilePath& profile, std::string key) {
    if (profile.empty() || key.size() != kKey)
      return;
    path_ = profile.Append("Sefar").Append("passwords");
    lost_ = base::PathExists(Aside());
    if (base::PathExists(path_)) {
      std::string sealed;
      if (!base::ReadFileToStringWithMaxSize(path_, &sealed, 16 << 20)) {
        LOG(ERROR) << "Sefar passwords cannot be read, none will be saved";
        return;
      }
      if (!Open(sealed, key)) {
        // Damaged, or sealed for a login password that was replaced by
        // somebody else. Never written over.
        LOG(WARNING) << "Sefar passwords do not open, kept aside";
        const auto aside = base::GetUniquePath(Aside());
        if (aside.empty() || !base::ReplaceFile(path_, aside, nullptr))
          return;
        lost_ = true;
        saved_.clear();
      }
    }
    key_ = std::move(key);
  }
  // Once there are threads to write on.
  void Open() {
    if (available())
      writer_ = std::make_unique<base::ImportantFileWriter>(
          path_, base::ThreadPool::CreateSequencedTaskRunner(
                     {base::MayBlock(), base::TaskShutdownBehavior::BLOCK_SHUTDOWN}));
  }
  bool available() const { return !key_.empty(); }
  // Were there passwords that no longer open?
  bool lost() const { return lost_; }

  // Sites nobody on the way can read or pretend to be.
  static bool Safe(const url::Origin& site) {
    return !site.opaque() &&
           (site.scheme() == "https" ||
            (site.scheme() == "http" && net::IsLocalhost(site.GetURL())));
  }

  std::vector<std::string> Names(const url::Origin& site) const {
    std::vector<std::string> names;
    if (const auto* logins = saved_.FindList("logins")) {
      for (const auto& item : *logins) {
        if (Is(item, "site", site.Serialize()))
          names.push_back(Text(item, "name"));
      }
    }
    return names;
  }
  std::optional<Login> Find(const url::Origin& site, const std::string& name) const {
    if (const auto* logins = saved_.FindList("logins")) {
      for (const auto& item : *logins) {
        if (Is(item, "site", site.Serialize()) && Is(item, "name", name))
          return Login{site, name, Text(item, "password")};
      }
    }
    return std::nullopt;
  }
  bool Never(const url::Origin& site) const {
    const auto* never = saved_.FindList("never");
    return never && never->contains(site.Serialize());
  }
  void Save(const Login& login) {
    if (!available() || !Fits(login))
      return;
    auto& logins = *saved_.EnsureList("logins");
    const std::string site = login.site.Serialize();
    for (auto& item : logins) {
      if (Is(item, "site", site) && Is(item, "name", login.name)) {
        item.GetDict().Set("password", login.password);
        Write();
        return;
      }
    }
    if (logins.size() >= kMaxLogins)
      return;
    base::DictValue item;
    item.Set("site", site);
    item.Set("name", login.name);
    item.Set("password", login.password);
    logins.Append(std::move(item));
    Write();
  }
  void SetNever(const url::Origin& site, bool never) {
    if (!available() || site.opaque())
      return;
    auto& sites = *saved_.EnsureList("never");
    sites.EraseValue(base::Value(site.Serialize()));
    if (never && sites.size() < kMaxLogins)
      sites.Append(site.Serialize());
    Write();
  }
  void Forget(const std::string& site, const std::string& name) {
    if (!available())
      return;
    saved_.EnsureList("logins")->EraseIf([&](const base::Value& item) {
      return Is(item, "site", site) && Is(item, "name", name);
    });
    Write();
  }

  // For the Passwords list: sites and names, no password.
  base::DictValue ForToolbar() const {
    base::DictValue out;
    out.Set("available", available());
    out.Set("lost", lost_);
    base::ListValue logins;
    if (const auto* saved = saved_.FindList("logins")) {
      for (const auto& item : *saved) {
        base::DictValue line;
        line.Set("site", Text(item, "site"));
        line.Set("name", Text(item, "name"));
        logins.Append(std::move(line));
      }
    }
    out.Set("logins", std::move(logins));
    const auto* never = saved_.FindList("never");
    out.Set("never", never ? never->Clone() : base::ListValue());
    return out;
  }

  static bool Fits(const Login& login) {
    return Safe(login.site) && !login.password.empty() &&
           login.password.size() <= kMaxPassword && login.name.size() <= kMaxName;
  }

  // What runs in a page, in a world of its own that the page's scripts do not
  // see. The first part finds the fields.
  static constexpr char kFields[] = R"js(
    const shown = e => e.isConnected && e.getClientRects().length > 0 &&
        getComputedStyle(e).visibility !== 'hidden';
    const usable = e => shown(e) && !e.disabled && !e.readOnly;
    const secrets = [...document.querySelectorAll('input[type=password]')].filter(shown);
    const nameOf = secret => {
      const all = [...(secret?.form || document).querySelectorAll('input')].filter(e =>
          shown(e) && ['text', 'email', 'tel'].includes(e.type));
      const before = secret ? all.filter(e =>
          e.compareDocumentPosition(secret) & Node.DOCUMENT_POSITION_FOLLOWING) : all;
      const hint = /\b(username|email|tel)\b/;
      return before.findLast(e => hint.test(e.autocomplete)) ||
          (secret ? before.at(-1) : all.find(e => e.type === 'email')) || null;
    };)js";

  // What was typed, when the person presses Enter or a button. A new
  // password written twice counts, not the old one above it.
  static std::string ReadScript() {
    return std::string("(() => {") + kFields + R"js(
      const over = [...document.querySelectorAll(':hover')].at(-1);
      const away = over?.closest('a[href]:not([href^="#"]):not([href^="javascript:"])');
      const secret = secrets.filter(e => e.value).at(-1);
      if (!secret || away) return {away: !!away};
      globalThis.sefarSecret = secret;
      return {site: location.origin, name: nameOf(secret)?.value.trim() || '',
              password: secret.value};
    })())js";
  }
  // Is the field still there? A page that shows it again refused it.
  static std::string AskScript() {
    return std::string("(() => {") + kFields + R"js(
      const old = globalThis.sefarSecret;
      return old ? (shown(old) ? 'same' : 'gone') : secrets.length ? 'again' : 'gone';
    })())js";
  }
  // The page may have changed since the person chose: the script looks at
  // where it runs before it writes anything.
  static std::string FillScript(const Login& login) {
    return std::string("(() => {") + kFields + "if (location.origin !== " +
           base::GetQuotedJSONString(login.site.Serialize()) +
           ") return false; const name = " + base::GetQuotedJSONString(login.name) +
           ", password = " + base::GetQuotedJSONString(login.password) + R"js(;
      const put = (e, text) => {
        if (!e || !text || !usable(e)) return false;
        e.focus();
        e.value = text;
        e.dispatchEvent(new InputEvent('input', {bubbles: true}));
        e.dispatchEvent(new Event('change', {bubbles: true}));
        return true;
      };
      const secret = secrets.find(e => usable(e) && e.autocomplete !== 'new-password');
      const named = put(nameOf(secret), name);
      return put(secret, password) || named;
    })())js";
  }

 private:
  static constexpr char kMagic[] = "SefarPasswords1\n";
  static constexpr size_t kNonce = 12;

  base::FilePath Aside() const { return path_.AddExtension("locked"); }
  static std::string Text(const base::Value& item, const char* what) {
    const auto* text = item.is_dict() ? item.GetDict().FindString(what) : nullptr;
    return text ? *text : std::string();
  }
  static bool Is(const base::Value& item, const char* what, const std::string& text) {
    const auto* saved = item.is_dict() ? item.GetDict().FindString(what) : nullptr;
    return saved && *saved == text;
  }
  bool Open(const std::string& sealed, const std::string& key) {
    const std::string magic(kMagic);
    if (sealed.size() < magic.size() + kNonce || !sealed.starts_with(magic))
      return false;
    crypto::Aead aead(crypto::Aead::AES_256_GCM, base::as_byte_span(key));
    std::string text;
    if (!aead.Open(std::string_view(sealed).substr(magic.size() + kNonce),
                   std::string_view(sealed).substr(magic.size(), kNonce), magic,
                   &text))
      return false;
    auto read = base::JSONReader::ReadDict(text, base::JSON_PARSE_RFC);
    if (!read)
      return false;
    saved_ = std::move(*read);
    return true;
  }
  // At once, and with a number for the seal that was never used before.
  void Write() {
    auto text = base::WriteJson(saved_);
    if (!writer_ || !text)
      return;
    const std::string magic(kMagic);
    const auto random = crypto::RandBytesAsVector(kNonce);
    const std::string nonce(random.begin(), random.end());
    crypto::Aead aead(crypto::Aead::AES_256_GCM, base::as_byte_span(key_));
    std::string sealed;
    if (aead.Seal(*text, nonce, magic, &sealed))
      writer_->WriteNow(magic + nonce + sealed);
  }

  base::FilePath path_;
  std::string key_;
  bool lost_ = false;
  base::DictValue saved_;
  std::unique_ptr<base::ImportantFileWriter> writer_;
};

}  // namespace sefar_browser
#endif
