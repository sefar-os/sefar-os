// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#include "components/services/sefar_pdf/pdf_pages_impl.h"

#include <algorithm>
#include <cmath>
#include <optional>
#include <utility>

#include "base/containers/span.h"
#include "base/strings/utf_string_conversions.h"
#include "third_party/pdfium/public/fpdf_text.h"
#include "third_party/pdfium/public/fpdfview.h"
#include "third_party/skia/include/core/SkBitmap.h"
#include "ui/gfx/codec/png_codec.h"
#include "ui/gfx/geometry/size.h"
#include "ui/gfx/geometry/size_f.h"

namespace sefar {
namespace {
constexpr int kMostPages = 10000;
// A page wider or taller than this is drawn smaller.
constexpr uint32_t kMostWidth = 4096;
constexpr double kMostPixels = 24e6;
}  // namespace

PdfPagesImpl::PdfPagesImpl(mojo::PendingReceiver<mojom::PdfPages> receiver)
    : receiver_(this, std::move(receiver)) {
  // No scripts of the document run: the library is used without a form
  // environment, and this build has no JavaScript for it.
  FPDF_LIBRARY_CONFIG config{};
  config.version = 2;
  FPDF_InitLibraryWithConfig(&config);
}

PdfPagesImpl::~PdfPagesImpl() {
  document_.reset();
  FPDF_DestroyLibrary();
}

void PdfPagesImpl::Open(mojo_base::BigBuffer file,
                        const std::string& password,
                        OpenCallback done) {
  document_.reset();
  const base::span<const uint8_t> bytes = file;
  file_.assign(bytes.begin(), bytes.end());
  document_.reset(FPDF_LoadMemDocument64(
      file_.data(), file_.size(),
      password.empty() ? nullptr : password.c_str()));
  std::vector<gfx::SizeF> pages;
  if (!document_) {
    std::move(done).Run(FPDF_GetLastError() == FPDF_ERR_PASSWORD, pages);
    return;
  }
  const int count = std::min(FPDF_GetPageCount(document_.get()), kMostPages);
  for (int i = 0; i < count; ++i) {
    FS_SIZEF size{};
    if (!FPDF_GetPageSizeByIndexF(document_.get(), i, &size) ||
        !(size.width > 0) || !(size.height > 0))
      size = {595, 842};  // A4, so that the pages after it keep their number.
    pages.emplace_back(size.width, size.height);
  }
  std::move(done).Run(false, pages);
}

void PdfPagesImpl::Draw(uint32_t number, uint32_t width, DrawCallback done) {
  mojo_base::BigBuffer none;
  ScopedFPDFPage page(document_ ? FPDF_LoadPage(document_.get(), number)
                                : nullptr);
  if (!page || !width) {
    std::move(done).Run(std::move(none));
    return;
  }
  const double wide = FPDF_GetPageWidthF(page.get());
  const double high = FPDF_GetPageHeightF(page.get());
  if (!(wide > 0) || !(high > 0)) {
    std::move(done).Run(std::move(none));
    return;
  }
  double w = std::min(width, kMostWidth);
  double h = w * high / wide;
  if (w * h > kMostPixels) {
    const double less = std::sqrt(kMostPixels / (w * h));
    w *= less;
    h *= less;
  }
  const gfx::Size size(std::max(1, static_cast<int>(w)),
                       std::max(1, static_cast<int>(h)));
  ScopedFPDFBitmap bitmap(
      FPDFBitmap_CreateEx(size.width(), size.height(), FPDFBitmap_BGRx, nullptr, 0));
  if (!bitmap) {
    std::move(done).Run(std::move(none));
    return;
  }
  FPDFBitmap_FillRect(bitmap.get(), 0, 0, size.width(), size.height(), 0xffffffff);
  FPDF_RenderPageBitmap(bitmap.get(), page.get(), 0, 0, size.width(),
                        size.height(), 0, FPDF_ANNOT | FPDF_LCD_TEXT);
  // The picture only crosses to the page beside it: quick, not small.
  SkBitmap picture;
  picture.installPixels(
      SkImageInfo::Make(size.width(), size.height(), kBGRA_8888_SkColorType,
                        kOpaque_SkAlphaType),
      FPDFBitmap_GetBuffer(bitmap.get()), FPDFBitmap_GetStride(bitmap.get()));
  std::optional<std::vector<uint8_t>> png =
      gfx::PNGCodec::FastEncodeBGRASkBitmap(picture,
                                            /*discard_transparency=*/true);
  std::move(done).Run(png ? mojo_base::BigBuffer(*png) : std::move(none));
}

void PdfPagesImpl::Text(uint32_t number, TextCallback done) {
  ScopedFPDFPage page(document_ ? FPDF_LoadPage(document_.get(), number)
                                : nullptr);
  ScopedFPDFTextPage text(page ? FPDFText_LoadPage(page.get()) : nullptr);
  const int count = text ? FPDFText_CountChars(text.get()) : 0;
  if (count <= 0) {
    std::move(done).Run(std::string());
    return;
  }
  std::u16string out(static_cast<size_t>(count) + 1, 0);
  const int got = FPDFText_GetText(
      text.get(), 0, count, reinterpret_cast<unsigned short*>(out.data()));
  out.resize(got > 0 ? got - 1 : 0);
  std::move(done).Run(base::UTF16ToUTF8(out));
}
}  // namespace sefar
