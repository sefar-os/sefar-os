// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// A tab that shows a PDF. The pages are drawn by another process; a local
// page (sefar-ui/pdf.html) shows the pictures it gets and tells which it
// needs. Neither the file nor its addresses reach that page.
#ifndef SEFAR_BROWSER_SEFAR_PDF_H_
#define SEFAR_BROWSER_SEFAR_PDF_H_

#include <algorithm>
#include <string>
#include <utility>
#include <vector>

#include "base/base64.h"
#include "base/files/file_path.h"
#include "base/functional/bind.h"
#include "base/i18n/case_conversion.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/logging.h"
#include "base/memory/ref_counted_memory.h"
#include "base/memory/weak_ptr.h"
#include "base/strings/escape.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/sequenced_task_runner.h"
#include "base/values.h"
#include "components/services/sefar_pdf/pdf_pages.mojom.h"
#include "content/public/browser/message_port_provider.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/service_process_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "mojo/public/cpp/bindings/remote.h"
#include "ui/gfx/geometry/size_f.h"
#include "url/gurl.h"

namespace sefar_browser {
class PdfView final : public content::WebContentsObserver {
 public:
  static constexpr char kPage[] = "file:///bin/sefar-ui/pdf.html";
  // "save", "copy" (with the text).
  using Tell =
      base::RepeatingCallback<void(const std::string& what, const std::string&)>;
  using Found = base::RepeatingCallback<void(int count, int current)>;

  PdfView(content::WebContents* page,
          const GURL& url,
          const std::string& name,
          scoped_refptr<base::RefCountedMemory> file,
          Tell tell,
          Found found)
      : content::WebContentsObserver(page),
        url_(url),
        name_(name),
        file_(std::move(file)),
        tell_(std::move(tell)),
        found_(std::move(found)) {}

  const GURL& url() const { return url_; }
  const std::string& name() const { return name_; }
  scoped_refptr<base::RefCountedMemory> file() const { return file_; }

  // Goes to the next page that has the words, or the one before.
  void Find(const std::string& words, bool forward, bool again) {
    words_ = base::i18n::ToLower(base::UTF8ToUTF16(words));
    if (words_.empty() || !pages_) {
      hits_.clear();
      return;
    }
    if (texts_.size() < pages_) {
      // Read once; the search goes on when all of it is here.
      if (reading_)
        return;
      reading_ = true;
      Read();
      return;
    }
    if (!again || hits_.empty())
      Search();
    else if (!hits_.empty())
      hit_ = (hit_ + (forward ? 1 : hits_.size() - 1)) % hits_.size();
    Show();
  }

  void DidFinishNavigation(content::NavigationHandle* handle) override {
    if (!handle->IsInPrimaryMainFrame() || !handle->HasCommitted() ||
        !handle->IsSameDocument() ||
        handle->GetURL().GetWithoutRef() != GURL(kPage) ||
        handle->GetURL().ref().size() > 4096)
      return;
    auto data = base::JSONReader::ReadDict(
        base::UnescapeBinaryURLComponent(handle->GetURL().ref()),
        base::JSON_PARSE_RFC);
    if (data)
      base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
          FROM_HERE, base::BindOnce(&PdfView::Command, weak_.GetWeakPtr(),
                                    std::move(*data)));
  }

 private:
  void Command(base::DictValue data) {
    const auto* what = data.FindString("what");
    if (!what)
      return;
    const int page = data.FindInt("page").value_or(-1);
    if (*what == "ready") {
      Open(std::string());
    } else if (*what == "password") {
      if (const auto* text = data.FindString("text"))
        Open(*text);
    } else if (*what == "draw" && page >= 0 &&
               static_cast<size_t>(page) < pages_ && service_) {
      service_->Draw(page, std::clamp(data.FindInt("width").value_or(0), 1, 4096),
                     base::BindOnce(&PdfView::Drawn, weak_.GetWeakPtr(), page));
    } else if (*what == "copy" && page >= 0 &&
               static_cast<size_t>(page) < pages_ && service_) {
      service_->Text(page, base::BindOnce(tell_, "copy"));
    } else if (*what == "save") {
      tell_.Run("save", std::string());
    }
  }
  void Open(const std::string& password) {
    pages_ = 0;
    texts_.clear();
    hits_.clear();
    reading_ = false;
    service_.reset();
    content::ServiceProcessHost::Launch(
        service_.BindNewPipeAndPassReceiver(),
        content::ServiceProcessHost::Options().WithDisplayName("Sefar PDF").Pass());
    service_.set_disconnect_handler(
        base::BindOnce(&PdfView::Failed, base::Unretained(this)));
    service_->Open(mojo_base::BigBuffer(base::span<const uint8_t>(*file_)),
                   password, base::BindOnce(&PdfView::Opened, weak_.GetWeakPtr(),
                                            !password.empty()));
  }
  void Opened(bool tried, bool locked, const std::vector<gfx::SizeF>& pages) {
    LOG(INFO) << "Sefar PDF pages=" << pages.size() << " locked=" << locked;
    base::DictValue data;
    if (locked) {
      data.Set("again", tried);
      Post("pdf-locked:", data);
      return;
    }
    if (pages.empty()) {
      Failed();
      return;
    }
    pages_ = pages.size();
    base::ListValue sizes;
    for (const auto& size : pages) {
      base::ListValue pair;
      pair.Append(size.width());
      pair.Append(size.height());
      sizes.Append(std::move(pair));
    }
    data.Set("name", name_);
    data.Set("pages", std::move(sizes));
    Post("pdf-open:", data);
  }
  void Drawn(int page, mojo_base::BigBuffer png) {
    base::DictValue data;
    data.Set("page", page);
    data.Set("png", base::Base64Encode(base::span<const uint8_t>(png)));
    Post("pdf-page:", data);
  }
  void Failed() {
    service_.reset();
    pages_ = 0;
    Post("pdf-failed:", base::DictValue());
  }
  void Read() {
    if (service_)
      service_->Text(texts_.size(),
                     base::BindOnce(&PdfView::GotText, weak_.GetWeakPtr()));
  }
  void GotText(const std::string& text) {
    texts_.push_back(base::i18n::ToLower(base::UTF8ToUTF16(text)));
    if (texts_.size() < pages_) {
      Read();
      return;
    }
    reading_ = false;
    Search();
    Show();
  }
  void Search() {
    hits_.clear();
    hit_ = 0;
    if (words_.empty())
      return;
    for (size_t page = 0; page < texts_.size() && hits_.size() < 100000; ++page) {
      for (size_t at = texts_[page].find(words_); at != std::u16string::npos;
           at = texts_[page].find(words_, at + words_.size()))
        hits_.push_back(page);
    }
  }
  void Show() {
    found_.Run(hits_.size(), hits_.empty() ? 0 : hit_ + 1);
    if (hits_.empty())
      return;
    base::DictValue data;
    data.Set("page", static_cast<int>(hits_[hit_]));
    Post("pdf-go:", data);
  }
  void Post(const char* kind, const base::DictValue& data) {
    auto json = base::WriteJson(data);
    if (json && web_contents() &&
        web_contents()->GetLastCommittedURL().GetWithoutRef() == GURL(kPage))
      content::MessagePortProvider::PostMessageToFrame(
          web_contents()->GetPrimaryPage(), nullptr, nullptr,
          base::UTF8ToUTF16(kind + *json));
  }

  const GURL url_;
  const std::string name_;
  const scoped_refptr<base::RefCountedMemory> file_;
  Tell tell_;
  Found found_;
  mojo::Remote<sefar::mojom::PdfPages> service_;
  size_t pages_ = 0;
  bool reading_ = false;
  std::u16string words_;
  std::vector<std::u16string> texts_;
  // The page of every match, and the one on show.
  std::vector<size_t> hits_;
  size_t hit_ = 0;
  base::WeakPtrFactory<PdfView> weak_{this};
};
}  // namespace sefar_browser
#endif
